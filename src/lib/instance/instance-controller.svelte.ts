import type { InstanceInfo, InstancePort } from "../tauri/desktop-adapter";

/** The desktop adapter ports InstanceController uses. */
export type InstanceControllerPorts = InstancePort;

/**
 * The signed-in Instance as the backend last stored it: kind, archive mode, version and the
 * Paperless-ngx Tika setting. The only reader of `getInstanceInfo`; Synchronization, Settings and
 * Info all show this one copy.
 */
export class InstanceController {
  /** `null` until read, or when it cannot be read. */
  info = $state<InstanceInfo | null>(null);
  loaded = $state(false);
  tikaSaveFailed = $state(false);

  readonly #adapter: InstanceControllerPorts;
  /** Counts loads and Tika changes: an answer read before a later one is stale. */
  #generation = 0;

  constructor(adapter: InstanceControllerPorts) {
    this.#adapter = adapter;
  }

  /**
   * Reads what the backend stored. The views call it when they open, because Synchronization
   * stores a newer version or archive mode while the app runs.
   */
  async load(): Promise<void> {
    const generation = ++this.#generation;
    let info: InstanceInfo | null;
    try {
      info = await this.#adapter.getInstanceInfo();
    } catch {
      info = null;
    }
    // A Tika change or a newer load came after this read started.
    if (generation !== this.#generation) return;
    this.info = info;
    this.loaded = true;
  }

  /**
   * Paperless-ngx: "Tika is enabled in Paperless-ngx". Shown at once; when it cannot be stored, the
   * switch goes back and `tikaSaveFailed` says so.
   */
  async setTikaEnabled(enabled: boolean): Promise<void> {
    const info = this.info;
    if (!info) return;
    this.#generation += 1;
    this.tikaSaveFailed = false;
    this.info = { ...info, tikaEnabled: enabled };
    try {
      await this.#adapter.setTikaEnabled(enabled);
    } catch {
      if (this.info) this.info = { ...this.info, tikaEnabled: !enabled };
      this.tikaSaveFailed = true;
    }
  }
}
