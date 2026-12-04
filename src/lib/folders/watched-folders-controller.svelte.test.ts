import { describe, expect, it, vi } from "vitest";
import { DEMO_PICKED_FOLDER, FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import type { WatchedFolder } from "../tauri/desktop-adapter";
import { WatchedFoldersController } from "./watched-folders-controller.svelte";

const paperless: WatchedFolder = {
  id: 1,
  path: "/home/anna/Documents/Paperless",
  exclusionPatterns: [],
  counts: { synchronized: 12, duplicate: 1, failed: 2, pending: 3 },
  available: true,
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

  describe("Exclusion Patterns editor", () => {
    it("opens for one folder at a time and closes again", async () => {
      const { controller } = setup();
      await controller.load();
      controller.toggleExclusions(1);
      expect(controller.editingPatternsOf).toBe(1);
      controller.patternDraft = "x";
      controller.toggleExclusions(1);
      expect(controller.editingPatternsOf).toBeNull();
      expect(controller.patternDraft).toBe("");
    });

    it("adds and removes patterns, saving each change", async () => {
      const { fake, controller } = setup();
      const save = vi.spyOn(fake, "setExclusionPatterns");
      await controller.load();
      controller.toggleExclusions(1);

      controller.patternDraft = " **/tmp/** ";
      await controller.addPattern();
      controller.patternDraft = "*.draft.pdf";
      await controller.addPattern();

      expect(save).toHaveBeenLastCalledWith(1, ["**/tmp/**", "*.draft.pdf"]);
      expect(controller.folders[0].exclusionPatterns).toEqual(["**/tmp/**", "*.draft.pdf"]);
      expect(fake.state.watchedFolders[0].exclusionPatterns).toEqual(["**/tmp/**", "*.draft.pdf"]);
      expect(controller.patternDraft).toBe("");

      await controller.removePattern("**/tmp/**");
      expect(save).toHaveBeenLastCalledWith(1, ["*.draft.pdf"]);
      expect(controller.folders[0].exclusionPatterns).toEqual(["*.draft.pdf"]);
      expect(controller.savingPatterns).toBe(false);
    });

    it("ignores an empty draft", async () => {
      const { fake, controller } = setup();
      const save = vi.spyOn(fake, "setExclusionPatterns");
      await controller.load();
      controller.toggleExclusions(1);
      controller.patternDraft = "   ";
      await controller.addPattern();
      expect(save).not.toHaveBeenCalled();
    });

    it("keeps a refused draft and shows why", async () => {
      const { controller } = setup();
      await controller.load();
      controller.toggleExclusions(1);
      controller.patternDraft = "/etc/**";
      await controller.addPattern();
      expect(controller.patternProblem).toEqual({ kind: "refused", refusal: { kind: "notRelative", pattern: "/etc/**" } });
      expect(controller.patternDraft).toBe("/etc/**");
      expect(controller.folders[0].exclusionPatterns).toEqual([]);

      controller.patternDraft = "tmp";
      await controller.addPattern();
      expect(controller.patternProblem).toBeNull();
    });

    it("reports a save that fails unexpectedly", async () => {
      const { fake, controller } = setup();
      fake.setExclusionPatterns = vi.fn().mockRejectedValue(new Error("ipc"));
      await controller.load();
      controller.toggleExclusions(1);
      controller.patternDraft = "tmp";
      await controller.addPattern();
      expect(controller.patternProblem).toEqual({ kind: "saveFailed" });
      expect(controller.patternDraft).toBe("tmp");
    });

    it("is free for the next pattern while the counts reload", async () => {
      const { fake, controller } = setup();
      await controller.load();
      controller.toggleExclusions(1);
      const waiting: (() => void)[] = [];
      const list = fake.listWatchedFolders.bind(fake);
      fake.listWatchedFolders = () => new Promise((resolve) => waiting.push(() => resolve(list())));

      controller.patternDraft = "tmp";
      const first = controller.addPattern();
      await vi.waitFor(() => expect(controller.patternDraft).toBe(""));
      expect(controller.savingPatterns).toBe(false);

      controller.patternDraft = "*.draft.pdf";
      const second = controller.addPattern();
      await vi.waitFor(() => expect(fake.state.watchedFolders[0].exclusionPatterns).toEqual(["tmp", "*.draft.pdf"]));
      waiting.forEach((release) => release());
      await Promise.all([first, second]);
      expect(controller.folders[0].exclusionPatterns).toEqual(["tmp", "*.draft.pdf"]);
    });

    it("reloads the counts after saving", async () => {
      const { fake, controller } = setup();
      await controller.load();
      controller.toggleExclusions(1);
      fake.state.watchedFolders[0].counts = { ...paperless.counts, pending: 0 };
      controller.patternDraft = "tmp";
      await controller.addPattern();
      expect(controller.folders[0].counts.pending).toBe(0);
    });
  });

  it("reloads when the backend reports a folder change, until stopped", async () => {
    const { fake, controller } = setup();
    await controller.load();
    const stop = controller.watchChanges();
    await vi.waitFor(() => expect(controller.folders[0].available).toBe(true));

    fake.setFolderAvailable(paperless.id, false);
    await vi.waitFor(() => expect(controller.folders[0].available).toBe(false));

    stop();
    fake.setFolderAvailable(paperless.id, true);
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(controller.folders[0].available).toBe(false);
  });

  it("stops listening even when stopped before the listener was registered", async () => {
    const { fake, controller } = setup();
    const unlisten = vi.fn();
    fake.onWatchedFoldersChanged = vi.fn().mockResolvedValue(unlisten);
    const stop = controller.watchChanges();
    stop();
    await vi.waitFor(() => expect(unlisten).toHaveBeenCalledOnce());
  });
});
