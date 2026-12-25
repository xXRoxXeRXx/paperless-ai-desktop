import type { AppPort } from "../tauri/desktop-adapter";

/** The app's source repository; the backend opens the same address (`Cargo.toml` `repository`). */
export const REPOSITORY_URL = "https://github.com/xXRoxXeRXx/paperless-ai-desktop";

/** The app's issue tracker on GitHub; the backend opens the same address. */
export const ISSUES_URL = `${REPOSITORY_URL}/issues`;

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

/** The desktop adapter ports AboutController uses. */
export type AboutControllerPorts = Pick<AppPort, "getAppVersion" | "openRepository" | "openIssues">;

/** Info: the app version, the repository and the open-source licences. */
export class AboutController {
  appVersion = $state<string | null>(null);
  loaded = $state(false);
  openFailed = $state(false);
  licenses = $state<LicenseList | null>(null);
  licensesOpen = $state(false);
  licensesFailed = $state(false);
  licenseQuery = $state("");

  readonly #adapter: AboutControllerPorts;
  readonly #loadLicenses: () => Promise<LicenseList>;

  constructor(adapter: AboutControllerPorts, loadLicenses: () => Promise<LicenseList> = loadLicenseList) {
    this.#adapter = adapter;
    this.#loadLicenses = loadLicenses;
  }

  /** Reads the app version; when it cannot be read it stays `null` and shows as unknown. */
  async load(): Promise<void> {
    try {
      this.appVersion = await this.#adapter.getAppVersion();
    } catch {
      this.appVersion = null;
    }
    this.loaded = true;
  }

  async openRepository(): Promise<void> {
    this.openFailed = false;
    try {
      await this.#adapter.openRepository();
    } catch {
      this.openFailed = true;
    }
  }

  async openIssues(): Promise<void> {
    this.openFailed = false;
    try {
      await this.#adapter.openIssues();
    } catch {
      this.openFailed = true;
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
