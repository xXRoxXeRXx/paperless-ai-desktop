import type { SyncPort, SyncProgress, SyncStatus } from "../tauri/desktop-adapter";
import { subscribeAll } from "../tauri/subscriptions";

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
      /** `null` until the first progress event, and when there is nothing to measure. */
      bytes: { done: number; total: number; percent: number } | null;
      currentFile: string | null;
      bytesPerSecond: number;
    }
  | { kind: "paused" }
  | { kind: "offline" }
  | { kind: "httpRefused" }
  | { kind: "proxyRefused" }
  | { kind: "clientCertificateMissing" }
  | { kind: "clientCertificateRefused" }
  | { kind: "clientCertificateExpired" }
  | { kind: "signInRequired" }
  | { kind: "companionMode" };

/** The desktop adapter ports SyncStatusController uses. */
export type SyncStatusControllerPorts = Pick<
  SyncPort,
  "getSyncStatus" | "onSyncStatusChanged" | "onSyncProgress" | "pauseSync" | "resumeSync"
>;

/**
 * The overall Synchronization state for the main window header: reads it from the backend,
 * follows the `sync-status` and `sync-progress` events, and pauses or resumes.
 */
export class SyncStatusController {
  status = $state<SyncStatus | null>(null);
  progress = $state<SyncProgress | null>(null);
  /** Pause or resume is running. */
  toggling = $state(false);
  /** The last pause or resume did not go through. */
  toggleFailed = $state(false);

  readonly #adapter: SyncStatusControllerPorts;

  constructor(adapter: SyncStatusControllerPorts) {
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
          bytes: progress && progress.totalBytes > 0 ? bytesView(progress) : null,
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
    try {
      const status = await this.#adapter.getSyncStatus();
      // An event that arrived meanwhile is newer than the answer.
      if (this.status === null) this.status = status;
    } catch {
      // Shown as synchronized below; the next event corrects it.
    }
    if (this.status === null) this.status = "synchronized";
  }

  /** Follows the backend's status and progress events. Returns a function that stops it. */
  watch(): () => void {
    return subscribeAll([
      this.#adapter.onSyncStatusChanged((status) => this.#applyStatus(status)),
      this.#adapter.onSyncProgress((progress) => (this.progress = progress)),
    ]);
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
        // A sign-in that became necessary meanwhile stays visible, as in the backend.
        if (this.status !== "signInRequired" && this.status !== "companionMode") this.status = "paused";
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

/** The percentage is rounded down: 100 % only when everything is done. */
function bytesView({ doneBytes, totalBytes }: SyncProgress) {
  const done = Math.min(Math.max(0, doneBytes), totalBytes);
  return { done, total: totalBytes, percent: Math.floor((done / totalBytes) * 100) };
}

/** A transfer rate in the user's language, e.g. "1.2 MB/s" / "1,2 MB/s". */
export function formatRate(bytesPerSecond: number, locale: string): string {
  return formatScaled(
    bytesPerSecond,
    ["byte-per-second", "kilobyte-per-second", "megabyte-per-second", "gigabyte-per-second"],
    locale,
  );
}

/** A size in the user's language, e.g. "1.2 MB" / "1,2 MB". */
export function formatBytes(bytes: number, locale: string): string {
  return formatScaled(bytes, ["byte", "kilobyte", "megabyte", "gigabyte"], locale);
}

/** A percentage in the user's language, e.g. "42%" / "42 %". */
export function formatPercent(percent: number, locale: string): string {
  return new Intl.NumberFormat(locale, { style: "percent" }).format(percent / 100);
}

function formatScaled(amount: number, units: string[], locale: string): string {
  let value = Math.max(0, amount);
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
