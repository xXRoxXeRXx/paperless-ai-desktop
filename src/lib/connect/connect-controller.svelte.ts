import type {
  Account,
  AccountPort,
  CertificateProblem,
  EnteredOptions,
  InstanceCheck,
  StoredOptions,
} from "../tauri/desktop-adapter";
import { AdvancedOptions } from "./advanced-options.svelte";
import type { ClientCertificatePorts } from "./client-certificate-form.svelte";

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
export type ConnectControllerPorts = Pick<AccountPort, "checkInstance" | "getStoredOptions"> & ClientCertificatePorts;

/** The i18n key of the message for each problem with the Client Certificate. */
export const CERTIFICATE_MESSAGES: Record<CertificateProblem, string> = {
  missing: "connect_certificate_missing",
  refused: "connect_certificate_refused",
  expired: "connect_certificate_expired",
};

/**
 * The connect screen's logic: the address the user types, checking it, and whether signing in
 * is possible. Editing the address or its advanced options discards the last result, so sign-in is
 * enabled only for the connection that was actually checked.
 */
export class ConnectController {
  url = $state("");
  checking = $state(false);
  result = $state<InstanceCheck | null>(null);
  /** The Account the user signs in to again: its address is fixed. `null` while they add one. */
  account = $state.raw<Account | null>(null);
  /** The Account's stored options are not known yet, so nobody may edit or check them. */
  optionsUnknown = $state(false);
  readonly options: AdvancedOptions;

  readonly #adapter: ConnectControllerPorts;
  readonly #onInstanceChange: (instance: ConnectedInstance | null, options: EnteredOptions) => void;
  /** Bumped on every check and edit; an answer for an older request is ignored. */
  #request = 0;
  /** The server the new options were entered for or last sent to; `null` without any. */
  #optionsServer: string | null = null;
  /** Another server, which gets the options only when the user continues once more. */
  #newServer = $state<string | null>(null);

  /**
   * `onInstanceChange` hears each new check result and the options it was made with, e.g.
   * `SignInController.setInstance`.
   */
  constructor(
    adapter: ConnectControllerPorts,
    onInstanceChange: (instance: ConnectedInstance | null, options: EnteredOptions) => void = () => {},
  ) {
    this.#adapter = adapter;
    this.#onInstanceChange = onInstanceChange;
    this.options = new AdvancedOptions(adapter, () => {
      // More options for another server do not make the earlier ones meant for it.
      this.#optionsServer = this.options.hasNew ? (this.#optionsServer ?? serverOf(this.url)) : null;
      this.#discardCheck();
    });
  }

  /** The checked Instance, when the check succeeded. */
  get instance(): ConnectedInstance | null {
    return this.result?.kind === "connected" ? this.result : null;
  }

  get canCheck(): boolean {
    return this.url.trim() !== "" && !this.checking && !this.options.certificate.reading;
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
      return { key: "connect_options_new_server", values: { server: this.#newServer }, tone: "info" };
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
   * once, with the options it has.
   */
  open(account: Account | null = null): void {
    this.account = account;
    this.options.reset();
    this.optionsUnknown = account !== null;
    this.#optionsServer = null;
    this.#changeUrl("");
    if (!account) return;
    this.#changeUrl(account.instanceUrl);
    void this.check();
  }

  /**
   * Reads the options stored for the Account. Without them there is no check and no sign-in: it
   * would replace them with none. Answers whether they are known; `checking`
   * then stays on for the check that follows.
   */
  async #loadOptions(accountId: number): Promise<boolean> {
    const request = ++this.#request;
    this.checking = true;
    this.#setResult(null);
    let stored: StoredOptions | null = null;
    try {
      stored = await this.#adapter.getStoredOptions(accountId);
    } catch {
      // Reported below; the next check tries again.
    }
    if (request !== this.#request) return false;
    if (stored === null) {
      this.checking = false;
      this.#setResult({ kind: "storedOptionsUnavailable" });
      return false;
    }
    this.options.setStored(stored);
    this.optionsUnknown = false;
    return true;
  }

  /** Whether the options may go to the address. Asks the user when it is another server. */
  #mayContinue(): boolean {
    const server = serverOf(this.url);
    const known = this.#optionsServer === null || this.#optionsServer === server;
    if (this.options.hasNew && !known && this.#newServer !== server) {
      this.#setResult(null);
      this.#newServer = server;
      this.options.open = true;
      return false;
    }
    this.#optionsServer = this.options.hasNew ? server : null;
    return true;
  }

  async check(): Promise<void> {
    if (!this.canCheck) return;
    if (this.account && this.optionsUnknown && !(await this.#loadOptions(this.account.id))) return;
    if (!this.#mayContinue()) return;
    const request = ++this.#request;
    this.checking = true;
    this.#setResult(null);
    // A chosen file whose password was not confirmed yet belongs to what the user continues with.
    const { certificate } = this.options;
    if (certificate.file) {
      const read = await certificate.read();
      // The user went on typing meanwhile.
      if (request !== this.#request) return;
      if (!read) {
        this.checking = false;
        this.options.open = true;
        return;
      }
    }
    let result: InstanceCheck;
    try {
      result = await this.#adapter.checkInstance(this.url, {
        accountId: this.account?.id,
        options: this.options.entered,
      });
    } catch {
      result = { kind: "notFound" };
    }
    if (request !== this.#request) return;
    this.checking = false;
    if (result.kind === "invalidProxyHeader") this.options.headers.refuse(result.index, result.problem);
    if (OPENS_OPTIONS.has(result.kind)) this.options.open = true;
    this.#setResult(result);
  }

  #setResult(result: InstanceCheck | null): void {
    this.result = result;
    this.#newServer = null;
    this.#onInstanceChange(this.instance, this.options.entered);
  }
}

/** Results the user answers with other options. */
const OPENS_OPTIONS: ReadonlySet<InstanceCheck["kind"]> = new Set([
  "proxyAnswers",
  "invalidProxyHeader",
  "clientCertificate",
  "certificateGone",
]);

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
    case "clientCertificate":
      return { key: CERTIFICATE_MESSAGES[result.problem], tone: "danger" };
    case "certificateGone":
      return { key: "connect_certificate_gone", tone: "danger" };
    case "storedOptionsUnavailable":
      return { key: "connect_stored_options_unavailable", tone: "danger" };
    case "unreachable":
      return {
        key: result.localNetworkPermission ? "connect_unreachable_local_network" : "connect_unreachable",
        tone: "danger",
      };
    case "notFound":
      return { key: "connect_not_found", tone: "danger" };
  }
}
