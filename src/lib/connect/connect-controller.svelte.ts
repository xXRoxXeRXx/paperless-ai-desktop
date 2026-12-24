import type { Account, AccountPort, InstanceCheck } from "../tauri/desktop-adapter";

export type ConnectedInstance = Extract<InstanceCheck, { kind: "connected" }>;

/**
 * Why the last check does not lead to the sign-in: an i18n key, its values and a tone. `info`
 * explains the way forward (Companion Mode) and is not an error.
 */
export interface ConnectMessage {
  key: string;
  values?: Record<string, string>;
  tone: "info" | "danger";
}

/** The desktop adapter ports ConnectController uses. */
export type ConnectControllerPorts = Pick<AccountPort, "checkInstance">;

/**
 * The connect screen's logic: the address the user types, checking it, and whether signing in
 * is possible. Editing the address discards the last result, so sign-in is enabled only for the
 * address that was actually checked.
 */
export class ConnectController {
  url = $state("");
  checking = $state(false);
  result = $state<InstanceCheck | null>(null);
  /** The Account the user signs in to again: its address is fixed. `null` while they add one. */
  account = $state.raw<Account | null>(null);

  readonly #adapter: ConnectControllerPorts;
  readonly #onInstanceChange: (instance: ConnectedInstance | null) => void;
  /** Bumped on every check and edit; an answer for an older request is ignored. */
  #request = 0;

  /** `onInstanceChange` hears each new check result, e.g. `SignInController.setInstance`. */
  constructor(
    adapter: ConnectControllerPorts,
    onInstanceChange: (instance: ConnectedInstance | null) => void = () => {},
  ) {
    this.#adapter = adapter;
    this.#onInstanceChange = onInstanceChange;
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

  /**
   * The screen shows the sign-in instead of the address: the address is checked, or it is fixed
   * because the user signs in to an Account again.
   */
  get atSignIn(): boolean {
    return this.account !== null || this.instance !== null;
  }

  get message(): ConnectMessage | null {
    return this.result ? messageFor(this.result) : null;
  }

  setUrl(value: string): void {
    if (this.account === null) this.#changeUrl(value);
  }

  #changeUrl(value: string): void {
    if (value === this.url) return;
    this.url = value;
    this.#request += 1;
    this.checking = false;
    this.#setResult(null);
  }

  /** Goes back from the sign-in to the address, which stays as typed and is checked again. */
  changeAddress(): void {
    if (this.account === null) this.#setResult(null);
  }

  /** Starts afresh, to add an Account or to sign in to `account` again. Its address is checked at once. */
  open(account: Account | null = null): void {
    this.account = account;
    this.#changeUrl("");
    if (!account) return;
    this.#changeUrl(account.instanceUrl);
    void this.check();
  }

  async check(): Promise<void> {
    if (!this.canCheck) return;
    const request = ++this.#request;
    this.checking = true;
    this.#setResult(null);
    let result: InstanceCheck;
    try {
      result = await this.#adapter.checkInstance(this.url);
    } catch {
      result = { kind: "notFound" };
    }
    if (request !== this.#request) return;
    this.checking = false;
    this.#setResult(result);
  }

  #setResult(result: InstanceCheck | null): void {
    this.result = result;
    this.#onInstanceChange(this.instance);
  }
}

export function messageFor(result: InstanceCheck): ConnectMessage | null {
  switch (result.kind) {
    case "connected":
      return null;
    case "companionMode":
      return { key: "connect_companion_mode", tone: "info" };
    case "versionTooOld":
      return { key: "connect_version_too_old", values: { found: result.found }, tone: "danger" };
    case "archiveNotSetUp":
      return { key: "connect_archive_not_set_up", tone: "danger" };
    case "hostNotAllowed":
      return { key: "connect_host_not_allowed", values: { host: result.host }, tone: "danger" };
    case "httpRefused":
      return { key: "connect_http_refused", tone: "danger" };
    case "notFound":
      return { key: "connect_not_found", tone: "danger" };
  }
}
