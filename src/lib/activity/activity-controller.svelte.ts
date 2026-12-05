import type { ActivityEntry, DesktopAdapter } from "../tauri/desktop-adapter";

export { locationOf } from "../problems/problems-controller.svelte";

/** How many entries show at first, and how many more each "Show more" adds. */
export const PAGE_SIZE = 20;

/** What went wrong in the Activity section itself. */
export type ActivityError = { kind: "loadFailed" } | { kind: "openFailed"; message: string };

/**
 * The Activity section: the backend's log of uploads, Duplicates, Document Versions and Failed
 * Synchronizations, newest first, and "Open in Paperless-AI" / "Open in Paperless-ngx" for entries
 * with a Document (and for the Duplicate Copy Paperless-ngx kept).
 * Reloads when a file finishes (sync progress) and when the overall state changes.
 */
export class ActivityController {
  items = $state<ActivityEntry[]>([]);
  loaded = $state(false);
  /** How many entries are shown; "Show more" raises it. */
  limit = $state(PAGE_SIZE);
  error = $state<ActivityError | null>(null);

  readonly #adapter: DesktopAdapter;
  #loading: Promise<void> | null = null;
  #reloadQueued = false;

  constructor(adapter: DesktopAdapter) {
    this.#adapter = adapter;
  }

  get visible(): ActivityEntry[] {
    return this.items.slice(0, this.limit);
  }

  get hasMore(): boolean {
    return this.items.length > this.limit;
  }

  /** Loads the log. A call while a load runs queues one more load instead of a second request. */
  load(): Promise<void> {
    if (this.#loading) {
      this.#reloadQueued = true;
      return this.#loading;
    }
    this.#loading = this.#load().finally(() => {
      this.#loading = null;
      if (this.#reloadQueued) {
        this.#reloadQueued = false;
        void this.load();
      }
    });
    return this.#loading;
  }

  async #load(): Promise<void> {
    try {
      this.items = await this.#adapter.listActivity();
      if (this.error?.kind === "loadFailed") this.error = null;
    } catch {
      this.error = { kind: "loadFailed" };
    } finally {
      this.loaded = true;
    }
  }

  /** Reloads when a file has been processed or the overall state changes. Returns a stop function. */
  watch(): () => void {
    let stopped = false;
    const stops: (() => void)[] = [];
    let lastDone: number | null = null;
    const keep = (unlisten: () => void) => {
      if (stopped) unlisten();
      else stops.push(unlisten);
    };
    void this.#adapter
      .onSyncStatusChanged(() => void this.load())
      .then(keep)
      .catch(() => {});
    void this.#adapter
      .onSyncProgress((progress) => {
        // A finished file raises `done`; the start of the next file alone changes nothing here.
        if (progress.done !== lastDone) {
          lastDone = progress.done;
          if (progress.done > 0) void this.load();
        }
      })
      .then(keep)
      .catch(() => {});
    return () => {
      stopped = true;
      for (const stop of stops.splice(0)) stop();
    };
  }

  showMore(): void {
    this.limit += PAGE_SIZE;
  }

  /** Opens the entry's Document in the browser. */
  open(entry: ActivityEntry): Promise<void> {
    return this.#openDocument(entry.documentId);
  }

  /** Opens the Duplicate Copy Paperless-ngx kept of a Duplicate. */
  openCopy(entry: ActivityEntry): Promise<void> {
    return this.#openDocument(entry.duplicateCopyDocumentId ?? null);
  }

  async #openDocument(documentId: number | null): Promise<void> {
    if (documentId === null) return;
    this.error = null;
    try {
      await this.#adapter.openDocument(documentId);
    } catch (error) {
      this.error = { kind: "openFailed", message: String(error) };
    }
  }

  dismissError(): void {
    this.error = null;
  }
}

/** The last segment of a relative path. */
export function fileNameOf(entry: ActivityEntry): string {
  return entry.relativePath.split("/").pop() || entry.relativePath;
}

/** When it happened, in the user's language: the time for today, else date and time. */
export function formatOccurredAt(occurredAt: number, locale: string, now: Date = new Date()): string {
  const date = new Date(occurredAt);
  const today = date.toDateString() === now.toDateString();
  const options: Intl.DateTimeFormatOptions = today
    ? { timeStyle: "short" }
    : { dateStyle: "medium", timeStyle: "short" };
  return new Intl.DateTimeFormat(locale, options).format(date);
}
