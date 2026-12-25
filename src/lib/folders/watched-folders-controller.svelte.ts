import type {
  AddFolderRefusal,
  ExclusionRefusal,
  SharedFolder,
  SyncPort,
  TagRefusal,
  WatchedFolder,
  WatchedFoldersPort,
} from "../tauri/desktop-adapter";
import { subscribeAll } from "../tauri/subscriptions";

/** What went wrong last: a refused folder (shown with its reason) or a call that failed. */
export type FolderProblem =
  | { kind: "refused"; refusal: AddFolderRefusal }
  | { kind: "loadFailed" }
  | { kind: "addFailed" }
  | { kind: "removeFailed" };

/** Why the Exclusion Patterns were not saved. */
export type PatternProblem = { kind: "refused"; refusal: ExclusionRefusal } | { kind: "saveFailed" };

/** Why the tag was not saved. */
export type TagProblem = { kind: "refused"; refusal: TagRefusal } | { kind: "saveFailed" };

/** The tag a new Watched Folder is offered. It is the same in every language. */
export const DEFAULT_FOLDER_TAG = "Paperless Desktop";

/** A message of the Watched Folders section: an i18n key and its values. */
export interface FolderMessage {
  key: string;
  values?: Record<string, string | number>;
}

/** The i18n key for each reason the backend refuses a folder. */
const ADD_REFUSAL_KEYS: Record<AddFolderRefusal["kind"], string> = {
  invalidPath: "folders_refused_invalid_path",
  notFound: "folders_refused_not_found",
  notADirectory: "folders_refused_not_a_directory",
  unreadable: "folders_refused_unreadable",
  alreadyWatched: "folders_refused_already_watched",
  insideWatchedFolder: "folders_refused_inside",
  containsWatchedFolder: "folders_refused_contains",
  tagHasComma: "folder_tag_refused_comma",
  tagTooLong: "folder_tag_refused_too_long",
  database: "folders_refused_database",
};

/** The i18n key for each reason the backend refuses Exclusion Patterns. */
const EXCLUSION_REFUSAL_KEYS: Record<ExclusionRefusal["kind"], string> = {
  notRelative: "exclusions_refused_not_relative",
  negation: "exclusions_refused_negation",
  invalidGlob: "exclusions_refused_invalid_glob",
  folderNotFound: "exclusions_refused_folder_not_found",
  database: "exclusions_refused_database",
};

/** The i18n key for each reason the backend refuses a tag. */
const TAG_REFUSAL_KEYS: Record<TagRefusal["kind"], string> = {
  tagHasComma: "folder_tag_refused_comma",
  tagTooLong: "folder_tag_refused_too_long",
  folderNotFound: "exclusions_refused_folder_not_found",
  database: "folder_tag_refused_database",
};

/** A refusal's fields (path, pattern, message, …) fill the values of its text. */
function refusalMessage<R extends { kind: string }>(keys: Record<R["kind"], string>, refusal: R): FolderMessage {
  const { kind, ...values } = refusal;
  return { key: keys[kind as R["kind"]], values: values as FolderMessage["values"] };
}

export function folderProblemMessage(problem: FolderProblem): FolderMessage {
  switch (problem.kind) {
    case "refused":
      return refusalMessage(ADD_REFUSAL_KEYS, problem.refusal);
    case "loadFailed":
      return { key: "folders_load_failed" };
    case "addFailed":
      return { key: "folders_add_failed" };
    case "removeFailed":
      return { key: "folders_remove_failed" };
  }
}

export function patternProblemMessage(problem: PatternProblem): FolderMessage {
  if (problem.kind === "saveFailed") return { key: "exclusions_save_failed" };
  return refusalMessage(EXCLUSION_REFUSAL_KEYS, problem.refusal);
}

export function tagProblemMessage(problem: TagProblem): FolderMessage {
  if (problem.kind === "saveFailed") return { key: "folder_tag_save_failed" };
  return refusalMessage(TAG_REFUSAL_KEYS, problem.refusal);
}

/** The desktop adapter ports WatchedFoldersController uses. */
export type WatchedFoldersControllerPorts = WatchedFoldersPort & Pick<SyncPort, "onSyncStatusChanged">;

/**
 * The Watched Folders section of the main window: the list with counts, adding through the native
 * folder picker and a dialog for the tag, removing after the user confirmed, and the settings (the tag
 * and the Exclusion Patterns) of one folder.
 */
export class WatchedFoldersController {
  folders = $state<WatchedFolder[]>([]);
  loaded = $state(false);
  /** The picker is open or the new folder is being added. */
  adding = $state(false);
  /** The picked folder that waits for the user's answer, because another Account watches it, too. */
  sharedCandidate = $state.raw<{ path: string; shared: SharedFolder[] } | null>(null);
  /** The picked folder whose tag the user is asked for; it is added once they confirm. */
  addCandidate = $state<string | null>(null);
  /** The folder the remove question is open for. */
  removalCandidate = $state<WatchedFolder | null>(null);
  removing = $state(false);
  problem = $state<FolderProblem | null>(null);
  /** The folder whose settings are open. */
  #settingsOf = $state<number | null>(null);
  /** The pattern typed into the editor. */
  patternDraft = $state("");
  savingPatterns = $state(false);
  patternProblem = $state<PatternProblem | null>(null);
  /** The tag typed for `addCandidate` or for the folder whose settings are open. */
  tagDraft = $state("");
  savingTag = $state(false);
  tagProblem = $state<TagProblem | null>(null);

  /** What the section says about `problem`. */
  get problemMessage(): FolderMessage | null {
    return this.problem ? folderProblemMessage(this.problem) : null;
  }

  /** What the Exclusion Patterns editor says about `patternProblem`. */
  get patternProblemMessage(): FolderMessage | null {
    return this.patternProblem ? patternProblemMessage(this.patternProblem) : null;
  }

  /** What the tag field says about `tagProblem`. */
  get tagProblemMessage(): FolderMessage | null {
    return this.tagProblem ? tagProblemMessage(this.tagProblem) : null;
  }

  /** The typed tag differs from the one of the open folder. */
  get tagChanged(): boolean {
    return this.tagDraft.trim() !== (this.editedFolder?.tag ?? "");
  }

  readonly #adapter: WatchedFoldersControllerPorts;
  /** Counts list reads and saved changes: a list read before a later one is out of date. */
  #generation = 0;

  readonly #onFilesForgotten: () => void;

  /** `onFilesForgotten` runs after Local Files of a folder were forgotten (its problems go, too). */
  constructor(adapter: WatchedFoldersControllerPorts, onFilesForgotten: () => void = () => {}) {
    this.#adapter = adapter;
    this.#onFilesForgotten = onFilesForgotten;
  }

  /**
   * Reloads the list whenever the backend reports a change on its own (a folder became available
   * or not), and when a run starts or ends: its uploads change the counts and tell whether the
   * Instance takes the tags. Returns the function that stops listening.
   */
  watchChanges(): () => void {
    return subscribeAll([
      this.#adapter.onWatchedFoldersChanged(() => void this.load()),
      this.#adapter.onSyncStatusChanged(() => void this.load()),
    ]);
  }

  async load(): Promise<void> {
    const generation = ++this.#generation;
    try {
      const folders = await this.#adapter.listWatchedFolders();
      // A newer read or a saved change came after this read started.
      if (generation !== this.#generation) return;
      this.folders = folders;
      if (this.problem?.kind === "loadFailed") this.problem = null;
    } catch {
      if (generation === this.#generation) this.problem = { kind: "loadFailed" };
    } finally {
      this.loaded = true;
    }
  }

  /**
   * Opens the folder picker (titled `pickerTitle`); `addCandidate` then asks for the tag of the
   * chosen folder. When another Account of the same Instance watches its files already,
   * `sharedCandidate` asks first.
   */
  async add(pickerTitle: string): Promise<void> {
    let picked: { path: string; shared: SharedFolder[] } | null = null;
    await this.#runAdd(async () => {
      const path = await this.#adapter.pickFolder(pickerTitle);
      if (path === null) return;
      picked = { path, shared: await this.#adapter.findSharedFolders(path) };
    });
    // Only now that nothing runs: a busy dialog cannot take the focus.
    const { path, shared } = picked ?? { path: null, shared: [] };
    if (path === null) return;
    if (shared.length > 0) this.sharedCandidate = { path, shared };
    else this.#askTag(path);
  }

  /** The user wants the folder although another Account watches it, too. */
  confirmShared(): void {
    const candidate = this.sharedCandidate;
    if (!candidate) return;
    this.sharedCandidate = null;
    this.#askTag(candidate.path);
  }

  cancelShared(): void {
    this.sharedCandidate = null;
  }

  #askTag(path: string): void {
    this.tagDraft = DEFAULT_FOLDER_TAG;
    this.tagProblem = null;
    this.addCandidate = path;
  }

  /** Adds the picked folder with the typed tag. The dialog stays open only when the tag is refused. */
  async confirmAdd(): Promise<void> {
    const path = this.addCandidate;
    if (path === null) return;
    this.tagProblem = null;
    await this.#runAdd(async () => {
      try {
        await this.#addPath(path, this.tagDraft);
      } finally {
        if (!this.tagProblem) this.addCandidate = null;
      }
    });
  }

  cancelAdd(): void {
    if (!this.adding) this.addCandidate = null;
  }

  async #runAdd(step: () => Promise<void>): Promise<void> {
    if (this.adding) return;
    this.adding = true;
    this.problem = null;
    try {
      await step();
    } catch {
      this.problem = { kind: "addFailed" };
    } finally {
      this.adding = false;
    }
  }

  async #addPath(path: string, tag: string): Promise<void> {
    const outcome = await this.#adapter.addWatchedFolder(path, tag);
    if (outcome.kind === "refused") {
      const { refusal } = outcome;
      if (refusal.kind === "tagHasComma" || refusal.kind === "tagTooLong") this.tagProblem = { kind: "refused", refusal };
      else this.problem = { kind: "refused", refusal };
      return;
    }
    await this.load();
  }

  /** Opens the question whether to remove `folder`. */
  askRemove(folder: WatchedFolder): void {
    this.problem = null;
    this.removalCandidate = folder;
  }

  cancelRemove(): void {
    if (!this.removing) this.removalCandidate = null;
  }

  async confirmRemove(): Promise<void> {
    const folder = this.removalCandidate;
    if (!folder || this.removing) return;
    this.removing = true;
    try {
      await this.#adapter.removeWatchedFolder(folder.id);
      this.#generation += 1;
      this.folders = this.folders.filter((candidate) => candidate.id !== folder.id);
      this.removalCandidate = null;
      this.#onFilesForgotten();
      await this.load();
    } catch {
      this.removalCandidate = null;
      this.problem = { kind: "removeFailed" };
    } finally {
      this.removing = false;
    }
  }

  /** Opens the settings of a folder. */
  openSettings(folderId: number): void {
    this.#settingsOf = folderId;
    this.patternDraft = "";
    this.patternProblem = null;
    this.tagDraft = this.editedFolder?.tag ?? "";
    this.tagProblem = null;
  }

  /** Closes the settings; a pattern or tag that was typed but not saved is dropped. */
  closeSettings(): void {
    if (this.savingPatterns || this.savingTag) return;
    this.#settingsOf = null;
    this.patternDraft = "";
    this.patternProblem = null;
  }

  /** Saves the typed tag of the open folder; an empty one removes it. */
  async saveTag(): Promise<void> {
    const folder = this.editedFolder;
    if (!folder || this.savingTag || !this.tagChanged) return;
    this.savingTag = true;
    this.tagProblem = null;
    try {
      const outcome = await this.#adapter.setFolderTag(folder.id, this.tagDraft);
      if (outcome.kind === "refused") {
        this.tagProblem = { kind: "refused", refusal: outcome.refusal };
        return;
      }
      this.#generation += 1;
      this.folders = this.folders.map((candidate) =>
        candidate.id === folder.id ? { ...candidate, tag: outcome.tag, tagRefused: false } : candidate,
      );
      this.tagDraft = outcome.tag ?? "";
    } catch {
      this.tagProblem = { kind: "saveFailed" };
      return;
    } finally {
      this.savingTag = false;
    }
    // A read that was under way is out of date now; what it would have shown is read again.
    await this.load();
  }

  /** Adds the typed pattern to the open folder; the draft is kept when it is refused. */
  async addPattern(): Promise<void> {
    const folder = this.editedFolder;
    const draft = this.patternDraft.trim();
    if (!folder || draft === "") return;
    await this.#savePatterns(folder.id, [...folder.exclusionPatterns, draft], () => (this.patternDraft = ""));
  }

  async removePattern(pattern: string): Promise<void> {
    const folder = this.editedFolder;
    if (!folder) return;
    await this.#savePatterns(
      folder.id,
      folder.exclusionPatterns.filter((candidate) => candidate !== pattern),
    );
  }

  /** The folder whose settings are open. */
  get editedFolder(): WatchedFolder | undefined {
    return this.folders.find((folder) => folder.id === this.#settingsOf);
  }

  /** Saves `patterns`; `onSaved` runs before the counts are reloaded, so the editor is free again. */
  async #savePatterns(folderId: number, patterns: string[], onSaved?: () => void): Promise<void> {
    if (this.savingPatterns) return;
    this.savingPatterns = true;
    this.patternProblem = null;
    let saved = false;
    try {
      const outcome = await this.#adapter.setExclusionPatterns(folderId, patterns);
      if (outcome.kind === "refused") {
        this.patternProblem = { kind: "refused", refusal: outcome.refusal };
        return;
      }
      this.#generation += 1;
      this.folders = this.folders.map((folder) =>
        folder.id === folderId ? { ...folder, exclusionPatterns: outcome.patterns } : folder,
      );
      onSaved?.();
      saved = true;
    } catch {
      this.patternProblem = { kind: "saveFailed" };
    } finally {
      this.savingPatterns = false;
    }
    // Excluded Local Files were forgotten: the counts changed.
    if (!saved) return;
    this.#onFilesForgotten();
    await this.load();
  }

  dismissProblem(): void {
    this.problem = null;
  }
}
