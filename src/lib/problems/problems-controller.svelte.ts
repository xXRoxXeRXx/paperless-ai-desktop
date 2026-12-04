import type { DesktopAdapter, FailedSynchronization } from "../tauri/desktop-adapter";

/** What went wrong in the Problems view itself. */
export type ProblemsError =
  | { kind: "loadFailed" }
  | { kind: "retryFailed" }
  | { kind: "revealNotFound"; fileName: string }
  | { kind: "revealFailed"; fileName: string; message: string };

/**
 * The Problems view: the Failed Synchronizations, retrying one or all, and showing a Local File
 * in the file manager. Reloads whenever the overall Synchronization state changes, so new
 * failures show up after a run.
 */
export class ProblemsController {
  items = $state<FailedSynchronization[]>([]);
  loaded = $state(false);
  /** Ids being retried right now. */
  retrying = $state<number[]>([]);
  retryingAll = $state(false);
  error = $state<ProblemsError | null>(null);

  readonly #adapter: DesktopAdapter;
  readonly #onRetried: () => void;

  /** `onRetried` runs after files went back to the queue (e.g. to refresh the folder counts). */
  constructor(adapter: DesktopAdapter, onRetried: () => void = () => {}) {
    this.#adapter = adapter;
    this.#onRetried = onRetried;
  }

  async load(): Promise<void> {
    try {
      this.items = await this.#adapter.listFailedSynchronizations();
      if (this.error?.kind === "loadFailed") this.error = null;
    } catch {
      this.error = { kind: "loadFailed" };
    } finally {
      this.loaded = true;
    }
  }

  /** Reloads on each change of the overall state. Returns a function that stops it. */
  watch(): () => void {
    let stopped = false;
    let stop: (() => void) | null = null;
    void this.#adapter
      .onSyncStatusChanged(() => void this.load())
      .then((unlisten) => {
        if (stopped) unlisten();
        else stop = unlisten;
      })
      .catch(() => {});
    return () => {
      stopped = true;
      stop?.();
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
