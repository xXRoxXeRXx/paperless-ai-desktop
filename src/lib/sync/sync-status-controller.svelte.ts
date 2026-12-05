import type { ArchiveMode, DesktopAdapter, InstanceKind, SyncProgress, SyncStatus } from "../tauri/desktop-adapter";

/** What the status header shows. */
export type StatusView =
  | { kind: "loading" }
  | { kind: "synchronized" }
  | {
      kind: "synchronizing";
      /** Finished in this run, and finished + still due; `null` until the first progress event. */
      done: number | null;
      total: number | null;
      remaining: number | null;
      currentFile: string | null;
      bytesPerSecond: number;
    }
  | { kind: "paused" }
  | { kind: "offline" }
  | { kind: "signInRequired" }
  | { kind: "companionMode" };

/**
 * The overall Synchronization state for the main window header: reads it from the backend,
 * follows the `sync-status` and `sync-progress` events, and pauses or resumes.
 */
export class SyncStatusController {
  status = $state<SyncStatus | null>(null);
  archiveMode = $state<ArchiveMode | null>(null);
  /** The kind and version of the signed-in Instance, as last read; `null` when unknown. */
  instanceKind = $state<InstanceKind | null>(null);
  instanceVersion = $state<string | null>(null);
  progress = $state<SyncProgress | null>(null);
  /** Pause or resume is running. */
  toggling = $state(false);
  /** The last pause or resume did not go through. */
  toggleFailed = $state(false);

  readonly #adapter: DesktopAdapter;

  constructor(adapter: DesktopAdapter) {
    this.#adapter = adapter;
  }

  get view(): StatusView {
    switch (this.status) {
      case null:
        return { kind: "loading" };
      case "synchronizing": {
        const progress = this.progress;
        return {
          kind: "synchronizing",
          done: progress?.done ?? null,
          total: progress?.total ?? null,
          remaining: progress ? Math.max(0, progress.total - progress.done) : null,
          currentFile: progress?.currentFile ?? null,
          bytesPerSecond: progress?.bytesPerSecond ?? 0,
        };
      }
      default:
        return { kind: this.status };
    }
  }

  /** Paused, or about to be: the button offers Resume. */
  get paused(): boolean {
    return this.status === "paused";
  }

  async load(): Promise<void> {
    const [status, instance] = await Promise.allSettled([
      this.#adapter.getSyncStatus(),
      this.#adapter.getInstanceInfo(),
    ]);
    // An event that arrived meanwhile is newer than the answer.
    if (status.status === "fulfilled" && this.status === null) this.status = status.value;
    if (instance.status === "fulfilled") {
      this.archiveMode = instance.value.archiveMode;
      this.instanceKind = instance.value.kind;
      this.instanceVersion = instance.value.version;
    }
    if (this.status === null) this.status = "synchronized";
  }

  /** Follows the backend's status and progress events. Returns a function that stops it. */
  watch(): () => void {
    const stops = [
      subscribe(this.#adapter.onSyncStatusChanged((status) => this.#applyStatus(status))),
      subscribe(this.#adapter.onSyncProgress((progress) => (this.progress = progress))),
    ];
    return () => stops.forEach((stop) => stop());
  }

  /** Pauses a running Synchronization or resumes a paused one. */
  async togglePause(): Promise<void> {
    if (this.toggling) return;
    const resume = this.paused;
    this.toggling = true;
    this.toggleFailed = false;
    try {
      if (resume) {
        await this.#adapter.resumeSync();
        // As the backend does; the runner reports `synchronizing` once it starts on due work.
        if (this.status === "paused") this.status = "synchronized";
      } else {
        await this.#adapter.pauseSync();
        this.status = "paused";
      }
    } catch {
      this.toggleFailed = true;
    } finally {
      this.toggling = false;
    }
  }

  #applyStatus(status: SyncStatus): void {
    // Progress of a finished run must not show up in the next one.
    if (status !== "synchronizing") this.progress = null;
    this.status = status;
  }
}

/** Registers a listener; stopping before the registration finished still removes it. */
function subscribe(registration: Promise<() => void>): () => void {
  let stopped = false;
  let stop: (() => void) | null = null;
  registration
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

/** A transfer rate in the user's language, e.g. "1.2 MB/s" / "1,2 MB/s". */
export function formatRate(bytesPerSecond: number, locale: string): string {
  const units = ["byte-per-second", "kilobyte-per-second", "megabyte-per-second", "gigabyte-per-second"];
  let value = Math.max(0, bytesPerSecond);
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return new Intl.NumberFormat(locale, {
    style: "unit",
    unit: units[unit],
    unitDisplay: "short",
    maximumFractionDigits: value < 10 && unit > 0 ? 1 : 0,
  }).format(value);
}

/** The host of an Instance address, for "waiting for paperless.example.com". */
export function instanceHost(url: string): string {
  try {
    return new URL(url).host || url;
  } catch {
    return url;
  }
}
