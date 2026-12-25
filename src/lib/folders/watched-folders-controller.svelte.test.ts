import { describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { DEMO_ACCOUNTS } from "../tauri/demo-accounts";
import { DEMO_PICKED_FOLDER, FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import type { AddFolderRefusal, ExclusionRefusal, TagRefusal, WatchedFolder } from "../tauri/desktop-adapter";
import {
  DEFAULT_FOLDER_TAG,
  type FolderMessage,
  folderProblemMessage,
  patternProblemMessage,
  tagProblemMessage,
  WatchedFoldersController,
} from "./watched-folders-controller.svelte";

const paperless: WatchedFolder = {
  id: 1,
  path: "/home/anna/Documents/Paperless",
  exclusionPatterns: [],
  tag: null,
  tagRefused: false,
  counts: { synchronized: 12, duplicate: 1, failed: 2, pending: 3 },
  available: true,
};

function setup(initial: ConstructorParameters<typeof FakeDesktopAdapter>[0] = {}) {
  const fake = new FakeDesktopAdapter({ watchedFolders: [paperless], ...initial });
  return { fake, controller: new WatchedFoldersController(fake) };
}

/** Picks the folder and confirms the dialog with the tag it offers. */
async function addPicked(controller: WatchedFoldersController): Promise<void> {
  await controller.add("title");
  await controller.confirmAdd();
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
    fake.failAlways("listWatchedFolders", new Error("db"));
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
    expect(controller.addCandidate).toBe(DEMO_PICKED_FOLDER);
    expect(controller.tagDraft).toBe("Paperless Desktop");
    expect(controller.folders).toHaveLength(1);
    await controller.confirmAdd();

    expect(controller.addCandidate).toBeNull();
    expect(controller.folders[1].tag).toBe(DEFAULT_FOLDER_TAG);
    expect(controller.folders.map((folder) => folder.path)).toEqual([paperless.path, DEMO_PICKED_FOLDER]);
    expect(controller.folders[1].counts).toEqual({ pending: 0, synchronized: 0, duplicate: 0, failed: 0 });
    expect(controller.adding).toBe(false);
    expect(controller.problem).toBeNull();
  });

  it("asks before it adds a folder another Account of the same Instance watches", async () => {
    const fake = new FakeDesktopAdapter({ accounts: DEMO_ACCOUNTS });
    await fake.signInWithApiKey({ url: "https://paperless.example.com", apiKey: "pai_demo_bob" });
    fake.setPickedFolder("/home/anna/Documents");
    const controller = new WatchedFoldersController(fake.forAccount(5));

    await controller.add("Choose");
    expect(controller.sharedCandidate).toEqual({
      path: "/home/anna/Documents",
      shared: [{ path: "/home/anna/Documents", accountName: "Private", existingPath: paperless.path }],
    });
    expect(controller.adding).toBe(false);
    controller.cancelShared();
    expect(controller.sharedCandidate).toBeNull();
    await expect(fake.forAccount(5).listWatchedFolders()).resolves.toEqual([]);

    await controller.add("Choose");
    controller.confirmShared();
    expect(controller.sharedCandidate).toBeNull();
    expect(controller.addCandidate).toBe("/home/anna/Documents");
    fake.failNext("addWatchedFolder");
    await controller.confirmAdd();
    expect(controller.addCandidate).toBeNull();
    expect(controller.problem).toEqual({ kind: "addFailed" });

    await controller.add("Choose");
    controller.confirmShared();
    await controller.confirmAdd();
    expect(controller.problem).toBeNull();
    expect(controller.folders.map((folder) => folder.path)).toEqual(["/home/anna/Documents"]);
  });

  it("does not ask on another Instance, and refuses an overlap within the Account", async () => {
    const fake = new FakeDesktopAdapter({ accounts: DEMO_ACCOUNTS });
    fake.setPickedFolder(paperless.path);
    const company = new WatchedFoldersController(fake.forAccount(2));
    await addPicked(company);
    expect(company.sharedCandidate).toBeNull();
    expect(company.folders.map((folder) => folder.path)).toContain(paperless.path);

    const own = new WatchedFoldersController(fake.forAccount(1));
    await addPicked(own);
    expect(own.sharedCandidate).toBeNull();
    expect(own.problem).toMatchObject({ kind: "refused", refusal: { kind: "alreadyWatched" } });
  });

  it("does nothing when the picker is cancelled", async () => {
    const { fake, controller } = setup({ pickedFolder: null });
    const add = vi.spyOn(fake, "addWatchedFolder");
    await controller.load();
    await controller.add("title");
    expect(controller.addCandidate).toBeNull();
    await controller.confirmAdd();
    expect(add).not.toHaveBeenCalled();
    expect(controller.folders).toHaveLength(1);
    expect(controller.problem).toBeNull();
  });

  it("adds nothing when the tag dialog is cancelled, and offers the default again", async () => {
    const { fake, controller } = setup();
    await controller.add("title");
    controller.tagDraft = "Other";
    controller.cancelAdd();
    expect(controller.addCandidate).toBeNull();
    expect(await fake.listWatchedFolders()).toHaveLength(1);

    await controller.add("title");
    expect(controller.tagDraft).toBe(DEFAULT_FOLDER_TAG);
  });

  it("keeps the dialog open for a refused tag, and adds without a tag when it is empty", async () => {
    const { controller } = setup();
    await controller.add("title");
    controller.tagDraft = "a, b";
    await controller.confirmAdd();
    expect(controller.addCandidate).toBe(DEMO_PICKED_FOLDER);
    expect(controller.tagProblemMessage).toEqual({ key: "folder_tag_refused_comma", values: {} });
    expect(controller.problem).toBeNull();

    controller.tagDraft = "  ";
    await controller.confirmAdd();
    expect(controller.addCandidate).toBeNull();
    expect(controller.tagProblem).toBeNull();
    expect(controller.folders.map((folder) => folder.tag)).toEqual([null, null]);
  });

  it("shows an overlap refusal with both folders", async () => {
    const { controller } = setup({ pickedFolder: "/home/anna/Documents/Paperless/Inbox" });
    await controller.load();
    await addPicked(controller);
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
    await addPicked(controller);
    expect(controller.problem).toMatchObject({ refusal: { kind: "containsWatchedFolder" } });

    fake.setPickedFolder("/home/anna/Documents/Paperless/");
    await addPicked(controller);
    expect(controller.problem).toMatchObject({ refusal: { kind: "alreadyWatched" } });

    controller.dismissProblem();
    expect(controller.problem).toBeNull();
  });

  it("reports an add that fails unexpectedly", async () => {
    const { fake, controller } = setup();
    fake.failAlways("addWatchedFolder", new Error("ipc"));
    await addPicked(controller);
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
    expect(await fake.listWatchedFolders()).toHaveLength(1);

    controller.askRemove(controller.folders[0]);
    await controller.confirmRemove();
    expect(await fake.listWatchedFolders()).toEqual([]);
    expect(controller.folders).toEqual([]);
    expect(controller.removalCandidate).toBeNull();
    expect(controller.removing).toBe(false);
  });

  it("does not bring back a removed folder when an older read answers late", async () => {
    const { fake, controller } = setup();
    await controller.load();
    const release = fake.holdNext("listWatchedFolders");
    const reading = controller.load();

    controller.askRemove(controller.folders[0]);
    await controller.confirmRemove();
    release();
    await reading;

    expect(controller.folders).toEqual([]);
  });

  it("reports a failed removal and keeps the folder", async () => {
    const { fake, controller } = setup();
    fake.failAlways("removeWatchedFolder", new Error("db"));
    await controller.load();
    controller.askRemove(controller.folders[0]);
    await controller.confirmRemove();
    expect(controller.problem).toEqual({ kind: "removeFailed" });
    expect(controller.folders).toHaveLength(1);
    expect(controller.removalCandidate).toBeNull();
  });

  it("adds the picked folder without asking first", async () => {
    const { fake, controller } = setup({ archiveMode: "builtin" });
    await addPicked(controller);
    expect(await fake.listWatchedFolders()).toHaveLength(2);
  });

  describe("folder settings", () => {
    it("changes and removes the tag", async () => {
      const { fake, controller } = setup();
      await controller.load();
      controller.openSettings(1);
      expect(controller.tagDraft).toBe("");
      expect(controller.tagChanged).toBe(false);

      controller.tagDraft = " Invoice ";
      expect(controller.tagChanged).toBe(true);
      await controller.saveTag();
      expect(controller.folders[0].tag).toBe("Invoice");
      expect(controller.tagDraft).toBe("Invoice");
      expect(controller.tagChanged).toBe(false);

      controller.tagDraft = "";
      await controller.saveTag();
      expect((await fake.listWatchedFolders())[0].tag).toBeNull();
    });

    it("reads the list again after saving, in place of a read it overtook", async () => {
      const { fake, controller } = setup();
      await controller.load();
      controller.openSettings(1);
      fake.setFolderAvailable(1, false);
      const release = fake.holdNext("listWatchedFolders");
      const reading = controller.load();
      controller.tagDraft = "Invoice";
      await controller.saveTag();
      release();
      await reading;
      expect(controller.folders[0]).toMatchObject({ tag: "Invoice", available: false });
    });

    it("keeps the typed tag when it is refused or saving fails", async () => {
      const { fake, controller } = setup();
      await controller.load();
      controller.openSettings(1);
      controller.tagDraft = "x".repeat(129);
      await controller.saveTag();
      expect(controller.tagProblemMessage).toEqual({ key: "folder_tag_refused_too_long", values: { max: 128 } });
      expect(controller.folders[0].tag).toBeNull();

      controller.tagDraft = "Invoice";
      fake.failNext("setFolderTag");
      await controller.saveTag();
      expect(controller.tagProblemMessage).toEqual({ key: "folder_tag_save_failed" });
      expect(controller.tagDraft).toBe("Invoice");
      expect(controller.savingTag).toBe(false);

      controller.closeSettings();
      controller.openSettings(1);
      expect(controller.tagDraft).toBe("");
      expect(controller.tagProblem).toBeNull();
    });

    it("opens for one folder at a time and closes again", async () => {
      const { controller } = setup();
      await controller.load();
      controller.openSettings(1);
      expect(controller.editedFolder?.id).toBe(1);
      controller.patternDraft = "x";
      controller.closeSettings();
      expect(controller.editedFolder).toBeUndefined();
      expect(controller.patternDraft).toBe("");
    });

    it("adds and removes patterns, saving each change", async () => {
      const { fake, controller } = setup();
      const save = vi.spyOn(fake, "setExclusionPatterns");
      await controller.load();
      controller.openSettings(1);

      controller.patternDraft = " **/tmp/** ";
      await controller.addPattern();
      controller.patternDraft = "*.draft.pdf";
      await controller.addPattern();

      expect(save).toHaveBeenLastCalledWith(1, ["**/tmp/**", "*.draft.pdf"]);
      expect(controller.folders[0].exclusionPatterns).toEqual(["**/tmp/**", "*.draft.pdf"]);
      expect((await fake.listWatchedFolders())[0].exclusionPatterns).toEqual(["**/tmp/**", "*.draft.pdf"]);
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
      controller.openSettings(1);
      controller.patternDraft = "   ";
      await controller.addPattern();
      expect(save).not.toHaveBeenCalled();
    });

    it("keeps a refused draft and shows why", async () => {
      const { controller } = setup();
      await controller.load();
      controller.openSettings(1);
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
      fake.failAlways("setExclusionPatterns", new Error("ipc"));
      await controller.load();
      controller.openSettings(1);
      controller.patternDraft = "tmp";
      await controller.addPattern();
      expect(controller.patternProblem).toEqual({ kind: "saveFailed" });
      expect(controller.patternDraft).toBe("tmp");
    });

    it("is free for the next pattern while the counts reload", async () => {
      const { fake, controller } = setup();
      await controller.load();
      controller.openSettings(1);
      const save = vi.spyOn(fake, "setExclusionPatterns");
      // Every reload of the list answers only when released.
      const release = fake.holdAll("listWatchedFolders");

      controller.patternDraft = "tmp";
      const first = controller.addPattern();
      await vi.waitFor(() => expect(controller.patternDraft).toBe(""));
      expect(controller.savingPatterns).toBe(false);

      controller.patternDraft = "*.draft.pdf";
      const second = controller.addPattern();
      await vi.waitFor(() => expect(save).toHaveBeenCalledTimes(2));
      release();
      await Promise.all([first, second]);
      expect(controller.folders[0].exclusionPatterns).toEqual(["tmp", "*.draft.pdf"]);
    });

    it("reloads the counts after saving", async () => {
      const { fake, controller } = setup();
      await controller.load();
      controller.openSettings(1);
      fake.setFolderCounts(paperless.id, { ...paperless.counts, pending: 0 });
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

  it("reloads when a run ends, so a refused tag shows", async () => {
    const { fake, controller } = setup({ watchedFolders: [{ ...paperless, tag: "Scan" }] });
    await controller.load();
    const stop = controller.watchChanges();
    await new Promise((resolve) => setTimeout(resolve, 10));
    fake.refuseFolderTag(paperless.id);
    fake.setSyncStatus("offline");
    await vi.waitFor(() => expect(controller.folders[0].tagRefused).toBe(true));
    stop();
  });

  it("stops listening even when stopped before the listener was registered", async () => {
    const { fake, controller } = setup();
    const list = vi.spyOn(fake, "listWatchedFolders");
    const stop = controller.watchChanges();
    stop();
    await new Promise((resolve) => setTimeout(resolve, 10));
    fake.setFolderAvailable(paperless.id, false);
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(list).not.toHaveBeenCalled();
  });
});

/** One refusal of every kind; a new kind fails to compile here until it gets a row. */
const ADD_REFUSALS: { [K in AddFolderRefusal["kind"]]: [Extract<AddFolderRefusal, { kind: K }>, FolderMessage] } = {
  invalidPath: [{ kind: "invalidPath", path: "C:" }, { key: "folders_refused_invalid_path", values: { path: "C:" } }],
  notFound: [{ kind: "notFound", path: "/gone" }, { key: "folders_refused_not_found", values: { path: "/gone" } }],
  notADirectory: [
    { kind: "notADirectory", path: "/a.pdf" },
    { key: "folders_refused_not_a_directory", values: { path: "/a.pdf" } },
  ],
  unreadable: [
    { kind: "unreadable", path: "/root", message: "access denied" },
    { key: "folders_refused_unreadable", values: { path: "/root", message: "access denied" } },
  ],
  alreadyWatched: [
    { kind: "alreadyWatched", path: "/scans" },
    { key: "folders_refused_already_watched", values: { path: "/scans" } },
  ],
  insideWatchedFolder: [
    { kind: "insideWatchedFolder", path: "/scans/2026", existingPath: "/scans" },
    { key: "folders_refused_inside", values: { path: "/scans/2026", existingPath: "/scans" } },
  ],
  containsWatchedFolder: [
    { kind: "containsWatchedFolder", path: "/home", existingPath: "/home/scans" },
    { key: "folders_refused_contains", values: { path: "/home", existingPath: "/home/scans" } },
  ],
  tagHasComma: [{ kind: "tagHasComma" }, { key: "folder_tag_refused_comma", values: {} }],
  tagTooLong: [{ kind: "tagTooLong", max: 128 }, { key: "folder_tag_refused_too_long", values: { max: 128 } }],
  database: [
    { kind: "database", message: "locked" },
    { key: "folders_refused_database", values: { message: "locked" } },
  ],
};

const EXCLUSION_REFUSALS: {
  [K in ExclusionRefusal["kind"]]: [Extract<ExclusionRefusal, { kind: K }>, FolderMessage];
} = {
  notRelative: [
    { kind: "notRelative", pattern: "/tmp/*" },
    { key: "exclusions_refused_not_relative", values: { pattern: "/tmp/*" } },
  ],
  negation: [{ kind: "negation", pattern: "!*.pdf" }, { key: "exclusions_refused_negation", values: { pattern: "!*.pdf" } }],
  invalidGlob: [
    { kind: "invalidGlob", pattern: "[a", message: "unclosed class" },
    { key: "exclusions_refused_invalid_glob", values: { pattern: "[a", message: "unclosed class" } },
  ],
  folderNotFound: [{ kind: "folderNotFound" }, { key: "exclusions_refused_folder_not_found", values: {} }],
  database: [{ kind: "database", message: "locked" }, { key: "exclusions_refused_database", values: { message: "locked" } }],
};

const TAG_REFUSALS: { [K in TagRefusal["kind"]]: [Extract<TagRefusal, { kind: K }>, FolderMessage] } = {
  tagHasComma: [{ kind: "tagHasComma" }, { key: "folder_tag_refused_comma", values: {} }],
  tagTooLong: [{ kind: "tagTooLong", max: 128 }, { key: "folder_tag_refused_too_long", values: { max: 128 } }],
  folderNotFound: [{ kind: "folderNotFound" }, { key: "exclusions_refused_folder_not_found", values: {} }],
  database: [
    { kind: "database", message: "disk full" },
    { key: "folder_tag_refused_database", values: { message: "disk full" } },
  ],
};

/** The `{name}` placeholders of a text. */
const placeholders = (text: string) => [...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1]);

/** The message has a text in both languages, and each of its placeholders a value. */
function expectTranslated(message: FolderMessage) {
  for (const texts of [en, de] as Record<string, string>[]) {
    const text = texts[message.key];
    expect(text, message.key).toBeDefined();
    for (const name of placeholders(text)) expect(message.values ?? {}, `${message.key} {${name}}`).toHaveProperty(name);
  }
}

describe("Watched Folder messages", () => {
  it.each(Object.values(ADD_REFUSALS))("names the add-folder refusal %o", (refusal, message) => {
    expect(folderProblemMessage({ kind: "refused", refusal })).toEqual(message);
    expectTranslated(message);
  });

  it.each(Object.values(EXCLUSION_REFUSALS))("names the Exclusion Pattern refusal %o", (refusal, message) => {
    expect(patternProblemMessage({ kind: "refused", refusal })).toEqual(message);
    expectTranslated(message);
  });

  it.each(Object.values(TAG_REFUSALS))("names the tag refusal %o", (refusal, message) => {
    expect(tagProblemMessage({ kind: "refused", refusal })).toEqual(message);
    expectTranslated(message);
  });

  it("names the calls that failed", () => {
    for (const [kind, key] of [
      ["loadFailed", "folders_load_failed"],
      ["addFailed", "folders_add_failed"],
      ["removeFailed", "folders_remove_failed"],
    ] as const) {
      expect(folderProblemMessage({ kind })).toEqual({ key });
      expectTranslated({ key });
    }
    expect(patternProblemMessage({ kind: "saveFailed" })).toEqual({ key: "exclusions_save_failed" });
    expectTranslated({ key: "exclusions_save_failed" });
    expect(tagProblemMessage({ kind: "saveFailed" })).toEqual({ key: "folder_tag_save_failed" });
    expectTranslated({ key: "folder_tag_save_failed" });
  });

  it("exposes the message of the current problem", async () => {
    const { controller } = setup();
    expect(controller.problemMessage).toBeNull();
    expect(controller.patternProblemMessage).toBeNull();
    controller.problem = { kind: "refused", refusal: ADD_REFUSALS.alreadyWatched[0] };
    expect(controller.problemMessage).toEqual(ADD_REFUSALS.alreadyWatched[1]);
    controller.patternProblem = { kind: "saveFailed" };
    expect(controller.patternProblemMessage).toEqual({ key: "exclusions_save_failed" });
  });
});
