import type { FailedSynchronization, ProblemsPort, SyncPort, WatchedFoldersPort } from "../tauri/desktop-adapter";
import { subscribeAll } from "../tauri/subscriptions";

/** What went wrong in the Problems view itself. */
export type ProblemsError =
  | { kind: "loadFailed" }
  | { kind: "retryFailed" }
  | { kind: "forgetFailed" }
  | { kind: "revealNotFound"; fileName: string }
  | { kind: "revealFailed"; fileName: string; message: string };

/** The desktop adapter ports ProblemsController uses. */
export type ProblemsControllerPorts = ProblemsPort &
  Pick<SyncPort, "onSyncStatusChanged" | "onSyncProgress"> &
  Pick<WatchedFoldersPort, "onWatchedFoldersChanged">;

/** How long to wait during a run before reading the list again: many files can finish in a second. */
export const PROGRESS_RELOAD_MS = 2000;

/**
 * The Problems view: the Failed Synchronizations, retrying one or all, and showing a Local File
 * in the file manager. Reloads whenever the overall Synchronization state changes, now and then
 * during a run, and after a scan changed Local Files, so new failures show up and gone ones do not stay.
 */
export class ProblemsController {
  items = $state<FailedSynchronization[]>([]);
  loaded = $state(false);
  /** Ids being retried right now. */
  retrying = $state<number[]>([]);
  retryingAll = $state(false);
  error = $state<ProblemsError | null>(null);

  readonly #adapter: ProblemsControllerPorts;
  readonly #onRetried: () => void;
  /** Counts list reads: only the answer of the latest one counts. */
  #generation = 0;

  /** `onRetried` runs after files went back to the queue (e.g. to refresh the folder counts). */
  constructor(adapter: ProblemsControllerPorts, onRetried: () => void = () => {}) {
    this.#adapter = adapter;
    this.#onRetried = onRetried;
  }

  async load(): Promise<void> {
    const generation = ++this.#generation;
    try {
      const items = await this.#adapter.listFailedSynchronizations();
      if (generation !== this.#generation) return;
      this.items = items;
      if (this.error?.kind === "loadFailed") this.error = null;
    } catch {
      if (generation === this.#generation) this.error = { kind: "loadFailed" };
    } finally {
      this.loaded = true;
    }
  }

  /**
   * Reloads on each change of the overall state or of the Watched Folders, and during a run at most
   * every `PROGRESS_RELOAD_MS`. Returns a function that stops it.
   */
  watch(): () => void {
    let timer: ReturnType<typeof setTimeout> | null = null;
    const stop = subscribeAll([
      this.#adapter.onSyncStatusChanged(() => void this.load()),
      this.#adapter.onWatchedFoldersChanged(() => void this.load()),
      this.#adapter.onSyncProgress(() => {
        timer ??= setTimeout(() => {
          timer = null;
          void this.load();
        }, PROGRESS_RELOAD_MS);
      }),
    ]);
    return () => {
      stop();
      if (timer !== null) clearTimeout(timer);
    };
  }

  isRetrying(id: number): boolean {
    return this.retryingAll || this.retrying.includes(id);
  }

  async retry(id: number): Promise<void> {
    if (this.isRetrying(id)) return;
    this.retrying = [...this.retrying, id];
    await this.#retry([id]);
    this.retrying = this.retrying.filter((candidate) => candidate !== id);
  }

  async retryAll(): Promise<void> {
    if (this.retryingAll || this.items.length === 0) return;
    this.retryingAll = true;
    await this.#retry(undefined);
    this.retryingAll = false;
  }

  /** Takes a failed Sent File off the list. One of a Watched Folder stays: a scan would find it again. */
  async forget(item: FailedSynchronization): Promise<void> {
    if (item.watchedFolderId !== null || this.isRetrying(item.id)) return;
    this.error = null;
    try {
      await this.#adapter.forgetSentFile(item.id);
      this.items = this.items.filter(({ id }) => id !== item.id);
    } catch {
      this.error = { kind: "forgetFailed" };
    }
    await this.load();
  }

  async reveal(item: FailedSynchronization): Promise<void> {
    this.error = null;
    try {
      const outcome = await this.#adapter.revealLocalFile(item.id);
      if (outcome.kind === "notFound") this.error = { kind: "revealNotFound", fileName: item.fileName };
      else if (outcome.kind === "failed")
        this.error = { kind: "revealFailed", fileName: item.fileName, message: outcome.message };
    } catch (error) {
      this.error = { kind: "revealFailed", fileName: item.fileName, message: String(error) };
    }
  }

  dismissError(): void {
    this.error = null;
  }

  async #retry(ids: number[] | undefined): Promise<void> {
    this.error = null;
    try {
      await this.#adapter.retryFailedSynchronizations(ids);
      this.items = ids ? this.items.filter((item) => !ids.includes(item.id)) : [];
      this.#onRetried();
    } catch {
      this.error = { kind: "retryFailed" };
    }
    // What the backend holds now (a file may have failed again meanwhile).
    await this.load();
  }
}

/** When a Synchronization failed, in the user's language, e.g. "4 Dec 2026, 10:12". */
export function formatFailedAt(failedAt: number, locale: string): string {
  return new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" }).format(new Date(failedAt));
}

/** The sub-folder of a Local File inside its Watched Folder, joined for display. */
export function locationOf(item: Pick<FailedSynchronization, "folderPath" | "relativePath">): string {
  const separator = item.folderPath.includes("\\") ? "\\" : "/";
  const segments = item.relativePath.split("/").slice(0, -1);
  const base = item.folderPath.replace(/[\\/]+$/, "") || item.folderPath;
  return segments.length ? [base, ...segments].join(separator) : base;
}
