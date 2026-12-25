import type { Account, AccountPort, EnteredProxyHeader, InstanceCheck } from "../tauri/desktop-adapter";
import { ProxyHeadersForm } from "./proxy-headers-form.svelte";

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
export type ConnectControllerPorts = Pick<AccountPort, "checkInstance" | "listProxyHeaderNames">;

/**
 * The connect screen's logic: the address the user types, checking it, and whether signing in
 * is possible. Editing the address or its Proxy Headers discards the last result, so sign-in is
 * enabled only for the connection that was actually checked.
 */
export class ConnectController {
  url = $state("");
  checking = $state(false);
  result = $state<InstanceCheck | null>(null);
  /** The Account the user signs in to again: its address is fixed. `null` while they add one. */
  account = $state.raw<Account | null>(null);
  /** The Account's stored Proxy Headers are not known yet, so nobody may edit or check them. */
  headersUnknown = $state(false);
  readonly headers = new ProxyHeadersForm(() => {
    this.#headersServer = serverOf(this.url) ?? this.#headersServer;
    this.#discardCheck();
  });

  readonly #adapter: ConnectControllerPorts;
  readonly #onInstanceChange: (instance: ConnectedInstance | null, proxyHeaders: EnteredProxyHeader[]) => void;
  /** Bumped on every check and edit; an answer for an older request is ignored. */
  #request = 0;
  /** The server the Proxy Headers were last entered for or sent to. */
  #headersServer: string | null = null;
  /** Another server, which gets the Proxy Headers only when the user continues once more. */
  #newServer = $state<string | null>(null);

  /**
   * `onInstanceChange` hears each new check result and the Proxy Headers it was made with, e.g.
   * `SignInController.setInstance`.
   */
  constructor(
    adapter: ConnectControllerPorts,
    onInstanceChange: (instance: ConnectedInstance | null, proxyHeaders: EnteredProxyHeader[]) => void = () => {},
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
    if (this.#newServer !== null) {
      return { key: "connect_headers_new_server", values: { server: this.#newServer }, tone: "info" };
    }
    return this.result ? messageFor(this.result) : null;
  }

  setUrl(value: string): void {
    if (this.account === null) this.#changeUrl(value);
  }

  #changeUrl(value: string): void {
    if (value === this.url) return;
    this.url = value;
    this.#discardCheck();
  }

  #discardCheck(): void {
    this.#request += 1;
    this.checking = false;
    this.#setResult(null);
  }

  /** Goes back from the sign-in to the address, which stays as typed and is checked again. */
  changeAddress(): void {
    if (this.account === null) this.#setResult(null);
  }

  /**
   * Starts afresh, to add an Account or to sign in to `account` again. Its address is checked at
   * once, with the Proxy Headers it has.
   */
  open(account: Account | null = null): void {
    this.account = account;
    this.headers.reset();
    this.headersUnknown = account !== null;
    this.#headersServer = null;
    this.#changeUrl("");
    if (!account) return;
    this.#changeUrl(account.instanceUrl);
    void this.check();
  }

  /**
   * Reads the names of the Account's Proxy Headers. Without them there is no check and no sign-in:
   * it would replace the stored headers with none. Answers whether they are known; `checking`
   * then stays on for the check that follows.
   */
  async #loadHeaders(accountId: number): Promise<boolean> {
    const request = ++this.#request;
    this.checking = true;
    this.#setResult(null);
    let names: string[] | null = null;
    try {
      names = await this.#adapter.listProxyHeaderNames(accountId);
    } catch {
      // Reported below; the next check tries again.
    }
    if (request !== this.#request) return false;
    if (names === null) {
      this.checking = false;
      this.#setResult({ kind: "storedHeadersUnavailable" });
      return false;
    }
    this.headers.setStored(names);
    this.headersUnknown = false;
    return true;
  }

  /** Whether the Proxy Headers may go to the address. Asks the user when it is another server. */
  #mayContinue(): boolean {
    const server = serverOf(this.url);
    const known = this.#headersServer === null || this.#headersServer === server;
    if (this.headers.hasValues && !known && this.#newServer !== server) {
      this.#setResult(null);
      this.#newServer = server;
      this.headers.open = true;
      return false;
    }
    this.#headersServer = server;
    return true;
  }

  async check(): Promise<void> {
    if (!this.canCheck) return;
    if (this.account && this.headersUnknown && !(await this.#loadHeaders(this.account.id))) return;
    if (!this.#mayContinue()) return;
    const request = ++this.#request;
    this.checking = true;
    this.#setResult(null);
    let result: InstanceCheck;
    try {
      result = await this.#adapter.checkInstance(this.url, {
        accountId: this.account?.id,
        proxyHeaders: this.headers.entered,
      });
    } catch {
      result = { kind: "notFound" };
    }
    if (request !== this.#request) return;
    this.checking = false;
    if (result.kind === "proxyAnswers") this.headers.open = true;
    if (result.kind === "invalidProxyHeader") this.headers.refuse(result.index, result.problem);
    this.#setResult(result);
  }

  #setResult(result: InstanceCheck | null): void {
    this.result = result;
    this.#newServer = null;
    this.#onInstanceChange(this.instance, this.headers.entered);
  }
}

/** Scheme, host and port of an address as typed; without a scheme it is `https`, as in the backend. */
function serverOf(address: string): string | null {
  const text = address.trim();
  if (text === "") return null;
  const url = text.includes("://") ? text : `https://${text}`;
  try {
    return new URL(url).origin;
  } catch {
    return url;
  }
}

export function messageFor(result: InstanceCheck): ConnectMessage | null {
  switch (result.kind) {
    case "connected":
    // The message is at the row.
    case "invalidProxyHeader":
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
    case "proxyAnswers":
      return { key: "connect_proxy_answers", tone: "danger" };
    case "storedHeadersUnavailable":
      return { key: "connect_stored_headers_unavailable", tone: "danger" };
    case "notFound":
      return { key: "connect_not_found", tone: "danger" };
  }
}
