import type { DesktopAdapter, InstanceCheck } from "../tauri/desktop-adapter";

export type ConnectedInstance = Extract<InstanceCheck, { kind: "connected" }>;

/** What the connect screen says about the last check: an i18n key, its values and a tone. */
export interface ConnectMessage {
  key: string;
  values?: Record<string, string>;
  tone: "success" | "danger";
}

/**
 * The connect screen's logic: the address the user types, checking it, and whether signing in
 * is possible. Editing the address discards the last result, so sign-in is enabled only for the
 * address that was actually checked.
 */
export class ConnectController {
  url = $state("");
  checking = $state(false);
  result = $state<InstanceCheck | null>(null);

  readonly #adapter: DesktopAdapter;
  /** Bumped on every check and edit; an answer for an older request is ignored. */
  #request = 0;

  constructor(adapter: DesktopAdapter) {
    this.#adapter = adapter;
  }

  /** The checked Instance, when the check succeeded. */
  get instance(): ConnectedInstance | null {
    return this.result?.kind === "connected" ? this.result : null;
  }

  get canCheck(): boolean {
    return this.url.trim() !== "" && !this.checking;
  }

  get canSignIn(): boolean {
    return !this.checking && this.instance !== null;
  }

  get message(): ConnectMessage | null {
    return this.result ? messageFor(this.result) : null;
  }

  setUrl(value: string): void {
    if (value === this.url) return;
    this.url = value;
    this.#request += 1;
    this.result = null;
    this.checking = false;
  }

  async check(): Promise<void> {
    if (!this.canCheck) return;
    const request = ++this.#request;
    this.checking = true;
    this.result = null;
    let result: InstanceCheck;
    try {
      result = await this.#adapter.checkInstance(this.url);
    } catch {
      result = { kind: "notFound" };
    }
    if (request !== this.#request) return;
    this.result = result;
    this.checking = false;
  }
}

export function messageFor(result: InstanceCheck): ConnectMessage {
  switch (result.kind) {
    case "connected":
      return {
        key: result.archiveMode === "builtin" ? "connect_connected_builtin" : "connect_connected_companion",
        tone: "success",
      };
    case "versionTooOld":
      return { key: "connect_version_too_old", values: { found: result.found }, tone: "danger" };
    case "archiveNotSetUp":
      return { key: "connect_archive_not_set_up", tone: "danger" };
    case "httpRefused":
      return { key: "connect_http_refused", tone: "danger" };
    case "notFound":
      return { key: "connect_not_found", tone: "danger" };
  }
}
