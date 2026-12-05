import type { DesktopAdapter, InstanceInfo } from "../tauri/desktop-adapter";

/** The app's source repository; the backend opens the same address (`Cargo.toml` `repository`). */
export const REPOSITORY_URL = "https://github.com/xXRoxXeRXx/paperless-ai-desktop";

/** One open-source component the app is built from (`scripts/generate-licenses.mjs`). */
export interface LicensedComponent {
  name: string;
  version: string;
  /** An SPDX expression, e.g. `MIT OR Apache-2.0`. */
  license: string;
  repository: string | null;
}

export interface LicenseList {
  rust: LicensedComponent[];
  npm: LicensedComponent[];
}

/** Reads the generated list. It is a separate chunk, loaded when the user opens it. */
export async function loadLicenseList(): Promise<LicenseList> {
  return (await import("./licenses.json")).default as LicenseList;
}

/** Components whose name or licence contains `query` (case ignored); all for an empty query. */
export function filterComponents(components: LicensedComponent[], query: string): LicensedComponent[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return components;
  return components.filter(
    (component) => component.name.toLowerCase().includes(needle) || component.license.toLowerCase().includes(needle),
  );
}

/** `https://github.com/owner/repo` -> `github.com/owner/repo`, for showing the address. */
export function displayUrl(url: string): string {
  return url.replace(/^https?:\/\//, "").replace(/\/$/, "");
}

/**
 * Settings → About: the app version, the Paperless-AI version of the Instance, the repository, the
 * log folder and the open-source licences.
 */
export class AboutController {
  appVersion = $state<string | null>(null);
  instance = $state<InstanceInfo | null>(null);
  loaded = $state(false);
  openFailed = $state(false);
  logFolderFailed = $state(false);
  licenses = $state<LicenseList | null>(null);
  licensesOpen = $state(false);
  licensesFailed = $state(false);
  licenseQuery = $state("");
  tikaSaveFailed = $state(false);

  readonly #adapter: DesktopAdapter;
  readonly #loadLicenses: () => Promise<LicenseList>;

  constructor(adapter: DesktopAdapter, loadLicenses: () => Promise<LicenseList> = loadLicenseList) {
    this.#adapter = adapter;
    this.#loadLicenses = loadLicenses;
  }

  /** Reads both versions; one that cannot be read stays `null` and shows as unknown. */
  async load(): Promise<void> {
    const [app, instance] = await Promise.allSettled([this.#adapter.getAppVersion(), this.#adapter.getInstanceInfo()]);
    this.appVersion = app.status === "fulfilled" ? app.value : null;
    this.instance = instance.status === "fulfilled" ? instance.value : null;
    this.loaded = true;
  }

  /**
   * Paperless-ngx: "Tika is enabled in Paperless-ngx". Shown at once; when it cannot be stored, the
   * switch goes back and `tikaSaveFailed` says so.
   */
  async setTikaEnabled(enabled: boolean): Promise<void> {
    const instance = this.instance;
    if (!instance) return;
    this.tikaSaveFailed = false;
    this.instance = { ...instance, tikaEnabled: enabled };
    try {
      await this.#adapter.setTikaEnabled(enabled);
    } catch {
      if (this.instance) this.instance = { ...this.instance, tikaEnabled: !enabled };
      this.tikaSaveFailed = true;
    }
  }

  async openRepository(): Promise<void> {
    this.openFailed = false;
    try {
      await this.#adapter.openRepository();
    } catch {
      this.openFailed = true;
    }
  }

  async openLogFolder(): Promise<void> {
    this.logFolderFailed = false;
    try {
      await this.#adapter.openLogFolder();
    } catch {
      this.logFolderFailed = true;
    }
  }

  /** Shows or hides the licence list; the list is read the first time it opens. */
  async toggleLicenses(): Promise<void> {
    this.licensesOpen = !this.licensesOpen;
    if (!this.licensesOpen || this.licenses) return;
    this.licensesFailed = false;
    try {
      this.licenses = await this.#loadLicenses();
    } catch {
      this.licensesFailed = true;
    }
  }

  get rustComponents(): LicensedComponent[] {
    return filterComponents(this.licenses?.rust ?? [], this.licenseQuery);
  }

  get npmComponents(): LicensedComponent[] {
    return filterComponents(this.licenses?.npm ?? [], this.licenseQuery);
  }
}
