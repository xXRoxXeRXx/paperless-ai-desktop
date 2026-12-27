import type { AvailableUpdate, UpdatesPort } from "../tauri/desktop-adapter";

/** Time between automatic checks while the app runs. */
export const CHECK_INTERVAL_MS = 24 * 60 * 60 * 1000;

/**
 * `preparing`: Synchronization pauses and running uploads finish. `downloading` / `installing`:
 * the plugin works. `error`: the install stopped; Synchronization runs again if it ran before.
 */
export type InstallState = "idle" | "preparing" | "downloading" | "installing" | "error";

/** Why the install stopped: an upload did not finish in time, or download/install failed. */
export type InstallError = "uploadsRunning" | "installFailed";

/** The result of the latest check, for Settings → About. */
export type CheckResult = "none" | "current" | "available" | "failed";

export interface Timers {
  setInterval(handler: () => void, ms: number): unknown;
  clearInterval(id: unknown): void;
}

const browserTimers: Timers = {
  setInterval: (handler, ms) => globalThis.setInterval(handler, ms),
  clearInterval: (id) => globalThis.clearInterval(id as ReturnType<typeof setInterval>),
};

/** The desktop adapter ports UpdateController uses. */
export type UpdateControllerPorts = UpdatesPort;

/**
 * Self-update (ported from Lymic's update controller): checks at start and every 24 hours while
 * the setting allows it, opens the dialog for a newer version, and installs it on request. Before
 * the install, Synchronization is paused and running uploads finish; the restarted app resumes it.
 */
export class UpdateController {
  /** `false` in the copy from the Microsoft Store, which the Store updates: nothing is checked. */
  supported = $state(true);
  available = $state<AvailableUpdate | null>(null);
  dialogOpen = $state(false);
  checking = $state(false);
  lastCheck = $state<CheckResult>("none");
  installState = $state<InstallState>("idle");
  installError = $state<InstallError | null>(null);
  downloadedBytes = $state(0);
  contentLength = $state<number | null>(null);

  readonly #adapter: UpdateControllerPorts;
  readonly #timers: Timers;

  constructor(adapter: UpdateControllerPorts, timers: Timers = browserTimers) {
    this.#adapter = adapter;
    this.#timers = timers;
  }

  get installing(): boolean {
    return this.installState === "preparing" || this.installState === "downloading" || this.installState === "installing";
  }

  /** Download progress in percent, when the size is known. */
  get progress(): number | null {
    if (!this.contentLength) return null;
    return Math.min(100, Math.round((this.downloadedBytes / this.contentLength) * 100));
  }

  /** Asks whether this copy updates itself; before `start`. */
  async load(): Promise<void> {
    try {
      this.supported = await this.#adapter.updatesItself();
    } catch {
      // Without an answer the app goes on as the copy of the installer.
    }
  }

  /**
   * Checks now and every 24 hours, each time only while `enabled()` says so (the setting can
   * change in between). Returns a function that stops the timer.
   */
  start(enabled: () => boolean): () => void {
    const tick = () => {
      if (enabled()) void this.check();
    };
    tick();
    const id = this.#timers.setInterval(tick, CHECK_INTERVAL_MS);
    return () => this.#timers.clearInterval(id);
  }

  /** Asks for a newer version; opens the dialog when there is one. */
  async check(): Promise<void> {
    if (!this.supported || this.checking || this.installing) return;
    this.checking = true;
    try {
      const update = await this.#adapter.checkForUpdate();
      this.available = update;
      this.lastCheck = update ? "available" : "current";
      if (update) {
        this.installState = "idle";
        this.installError = null;
        this.dialogOpen = true;
      }
    } catch {
      // Offline or no release yet: try again at the next check.
      this.lastCheck = "failed";
    } finally {
      this.checking = false;
    }
  }

  /** Opens the dialog again for the update found earlier. */
  show(): void {
    if (this.available) this.dialogOpen = true;
  }

  /** "Later": the dialog comes back at the next check. */
  later(): void {
    if (this.installing) return;
    this.dialogOpen = false;
  }

  /** "Install and restart". */
  async install(): Promise<void> {
    if (!this.available || this.installing) return;
    this.installError = null;
    this.downloadedBytes = 0;
    this.contentLength = null;
    this.installState = "preparing";
    try {
      await this.#adapter.prepareUpdate();
    } catch {
      await this.#fail("uploadsRunning");
      return;
    }
    this.installState = "downloading";
    try {
      await this.#adapter.installUpdate((event) => {
        if (event.kind === "started") this.contentLength = event.contentLength;
        else if (event.kind === "progress") this.downloadedBytes += event.chunkLength;
        else this.installState = "installing";
      });
      this.installState = "installing";
      await this.#adapter.relaunch();
    } catch {
      await this.#fail("installFailed");
    }
  }

  async #fail(reason: InstallError): Promise<void> {
    try {
      await this.#adapter.abandonUpdate();
    } catch {
      // The pause stays; the user can resume from the main window.
    }
    this.installError = reason;
    this.installState = "error";
  }
}
