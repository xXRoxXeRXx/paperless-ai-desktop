import { describe, expect, it, vi } from "vitest";
import { DEMO_PICKED_FOLDER, FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import type { WatchedFolder } from "../tauri/desktop-adapter";
import { WatchedFoldersController } from "./watched-folders-controller.svelte";

const paperless: WatchedFolder = {
  id: 1,
  path: "/home/anna/Documents/Paperless",
  counts: { synchronized: 12, duplicate: 1, failed: 2, pending: 3 },
};

function setup(initial: ConstructorParameters<typeof FakeDesktopAdapter>[0] = {}) {
  const fake = new FakeDesktopAdapter({ watchedFolders: [paperless], ...initial });
  return { fake, controller: new WatchedFoldersController(fake) };
}

describe("WatchedFoldersController", () => {
  it("loads the folders with their counts", async () => {
    const { controller } = setup();
    expect(controller.loaded).toBe(false);
    await controller.load();
    expect(controller.loaded).toBe(true);
    expect(controller.folders).toEqual([paperless]);
  });

  it("reports a failed load", async () => {
    const { fake, controller } = setup();
    fake.listWatchedFolders = vi.fn().mockRejectedValue(new Error("db"));
    await controller.load();
    expect(controller.loaded).toBe(true);
    expect(controller.problem).toEqual({ kind: "loadFailed" });
  });

  it("adds the folder chosen in the picker and lists it", async () => {
    const { fake, controller } = setup();
    const pick = vi.spyOn(fake, "pickFolder");
    await controller.load();

    await controller.add("Choose a folder");

    expect(pick).toHaveBeenCalledWith("Choose a folder");
    expect(controller.folders.map((folder) => folder.path)).toEqual([paperless.path, DEMO_PICKED_FOLDER]);
    expect(controller.folders[1].counts).toEqual({ pending: 0, synchronized: 0, duplicate: 0, failed: 0 });
    expect(controller.adding).toBe(false);
    expect(controller.problem).toBeNull();
  });

  it("does nothing when the picker is cancelled", async () => {
    const { fake, controller } = setup({ pickedFolder: null });
    const add = vi.spyOn(fake, "addWatchedFolder");
    await controller.load();
    await controller.add("title");
    expect(add).not.toHaveBeenCalled();
    expect(controller.folders).toHaveLength(1);
    expect(controller.problem).toBeNull();
  });

  it("shows an overlap refusal with both folders", async () => {
    const { controller } = setup({ pickedFolder: "/home/anna/Documents/Paperless/Inbox" });
    await controller.load();
    await controller.add("title");
    expect(controller.problem).toEqual({
      kind: "refused",
      refusal: {
        kind: "insideWatchedFolder",
        path: "/home/anna/Documents/Paperless/Inbox",
        existingPath: paperless.path,
      },
    });
    expect(controller.folders).toHaveLength(1);
  });

  it("refuses a folder that contains a Watched Folder, and the same folder again", async () => {
    const { fake, controller } = setup({ pickedFolder: "/home/anna" });
    await controller.add("title");
    expect(controller.problem).toMatchObject({ refusal: { kind: "containsWatchedFolder" } });

    fake.state.pickedFolder = "/home/anna/Documents/Paperless/";
    await controller.add("title");
    expect(controller.problem).toMatchObject({ refusal: { kind: "alreadyWatched" } });

    controller.dismissProblem();
    expect(controller.problem).toBeNull();
  });

  it("reports an add that fails unexpectedly", async () => {
    const { fake, controller } = setup();
    fake.addWatchedFolder = vi.fn().mockRejectedValue(new Error("ipc"));
    await controller.add("title");
    expect(controller.problem).toEqual({ kind: "addFailed" });
    expect(controller.adding).toBe(false);
  });

  it("removes a folder only after confirmation", async () => {
    const { fake, controller } = setup();
    await controller.load();

    controller.askRemove(controller.folders[0]);
    expect(controller.removalCandidate?.id).toBe(1);
    controller.cancelRemove();
    expect(controller.removalCandidate).toBeNull();
    expect(fake.state.watchedFolders).toHaveLength(1);

    controller.askRemove(controller.folders[0]);
    await controller.confirmRemove();
    expect(fake.state.watchedFolders).toEqual([]);
    expect(controller.folders).toEqual([]);
    expect(controller.removalCandidate).toBeNull();
    expect(controller.removing).toBe(false);
  });

  it("reports a failed removal and keeps the folder", async () => {
    const { fake, controller } = setup();
    fake.removeWatchedFolder = vi.fn().mockRejectedValue(new Error("db"));
    await controller.load();
    controller.askRemove(controller.folders[0]);
    await controller.confirmRemove();
    expect(controller.problem).toEqual({ kind: "removeFailed" });
    expect(controller.folders).toHaveLength(1);
    expect(controller.removalCandidate).toBeNull();
  });

  it("adds without a warning in the Built-in Archive", async () => {
    const { fake, controller } = setup({ archiveMode: "builtin" });
    await controller.add("title");
    expect(controller.companionWarning).toBeNull();
    expect(fake.state.watchedFolders).toHaveLength(2);
  });

  it("warns in Companion Mode before adding, and Cancel adds nothing", async () => {
    const { fake, controller } = setup({ archiveMode: "paperless" });
    await controller.add("title");
    expect(controller.companionWarning).toEqual({ path: DEMO_PICKED_FOLDER });
    expect(controller.adding).toBe(false);
    expect(fake.state.watchedFolders).toHaveLength(1);

    controller.cancelCompanionWarning();
    expect(controller.companionWarning).toBeNull();
    expect(fake.state.watchedFolders).toHaveLength(1);
  });

  it("adds anyway, and asks again next time unless told not to", async () => {
    const { fake, controller } = setup({ archiveMode: "paperless" });
    await controller.add("title");
    await controller.confirmCompanionWarning(false);
    expect(controller.companionWarning).toBeNull();
    expect(controller.folders.map((folder) => folder.path)).toContain(DEMO_PICKED_FOLDER);
    expect(fake.state.companionWarningDismissed).toBe(false);

    fake.state.pickedFolder = "/home/anna/Letters";
    await controller.add("title");
    expect(controller.companionWarning).toEqual({ path: "/home/anna/Letters" });
    await controller.confirmCompanionWarning(true);
    expect(fake.state.companionWarningDismissed).toBe(true);
    expect(fake.state.watchedFolders).toHaveLength(3);

    fake.state.pickedFolder = "/home/anna/Receipts";
    await controller.add("title");
    expect(controller.companionWarning).toBeNull();
    expect(fake.state.watchedFolders).toHaveLength(4);
  });

  it("shows a refusal after Add anyway", async () => {
    const { controller } = setup({ archiveMode: "paperless", pickedFolder: paperless.path });
    await controller.add("title");
    await controller.confirmCompanionWarning(false);
    expect(controller.problem).toMatchObject({ refusal: { kind: "alreadyWatched" } });
  });
});
