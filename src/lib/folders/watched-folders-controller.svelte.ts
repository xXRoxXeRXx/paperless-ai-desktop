import type { AddFolderRefusal, DesktopAdapter, WatchedFolder } from "../tauri/desktop-adapter";

/** What went wrong last: a refused folder (shown with its reason) or a call that failed. */
export type FolderProblem =
  | { kind: "refused"; refusal: AddFolderRefusal }
  | { kind: "loadFailed" }
  | { kind: "addFailed" }
  | { kind: "removeFailed" };

/**
 * The Watched Folders section of the main window: the list with counts, adding through the native
 * folder picker, and removing after the user confirmed.
 */
export class WatchedFoldersController {
  folders = $state<WatchedFolder[]>([]);
  loaded = $state(false);
  /** The picker is open or the new folder is being added. */
  adding = $state(false);
  /** Companion Mode: the picked folder waits for the warning to be answered. */
  companionWarning = $state<{ path: string } | null>(null);
  /** The folder the remove question is open for. */
  removalCandidate = $state<WatchedFolder | null>(null);
  removing = $state(false);
  problem = $state<FolderProblem | null>(null);

  readonly #adapter: DesktopAdapter;

  constructor(adapter: DesktopAdapter) {
    this.#adapter = adapter;
  }

  async load(): Promise<void> {
    try {
      this.folders = await this.#adapter.listWatchedFolders();
      if (this.problem?.kind === "loadFailed") this.problem = null;
    } catch {
      this.problem = { kind: "loadFailed" };
    } finally {
      this.loaded = true;
    }
  }

  /** Opens the folder picker (titled `pickerTitle`) and adds the chosen folder. */
  async add(pickerTitle: string): Promise<void> {
    if (this.adding) return;
    this.adding = true;
    this.problem = null;
    try {
      const path = await this.#adapter.pickFolder(pickerTitle);
      if (path === null) return;
      if (await this.#adapter.companionWarningNeeded()) {
        this.companionWarning = { path };
        return;
      }
      await this.#addPath(path);
    } catch {
      this.problem = { kind: "addFailed" };
    } finally {
      this.adding = false;
    }
  }

  /** "Add anyway" in the Companion Mode warning; `dontShowAgain` is the checkbox. */
  async confirmCompanionWarning(dontShowAgain: boolean): Promise<void> {
    const pending = this.companionWarning;
    if (!pending || this.adding) return;
    this.adding = true;
    try {
      if (dontShowAgain) await this.#adapter.dismissCompanionWarning();
      this.companionWarning = null;
      await this.#addPath(pending.path);
    } catch {
      this.companionWarning = null;
      this.problem = { kind: "addFailed" };
    } finally {
      this.adding = false;
    }
  }

  /** "Cancel" in the Companion Mode warning: the folder is not added. */
  cancelCompanionWarning(): void {
    if (!this.adding) this.companionWarning = null;
  }

  async #addPath(path: string): Promise<void> {
    const outcome = await this.#adapter.addWatchedFolder(path);
    if (outcome.kind === "refused") {
      this.problem = { kind: "refused", refusal: outcome.refusal };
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
      this.folders = this.folders.filter((candidate) => candidate.id !== folder.id);
      this.removalCandidate = null;
      await this.load();
    } catch {
      this.removalCandidate = null;
      this.problem = { kind: "removeFailed" };
    } finally {
      this.removing = false;
    }
  }

  dismissProblem(): void {
    this.problem = null;
  }
}
