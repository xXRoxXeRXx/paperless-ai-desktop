import type {
  Account,
  AccountPort,
  BrowserAnswer,
  EnteredOptions,
  SignInFailure,
  SignInOutcome,
  SignInProvider,
  SignInTarget,
  SingleSignOnOffer,
} from "../tauri/desktop-adapter";
import { subscribeAll } from "../tauri/subscriptions";
import { CERTIFICATE_MESSAGES, type ConnectedInstance } from "./connect-controller.svelte";

/** A finished sign-in; `unavailable` when the Account's database cannot be opened. */
export type SignedIn = Extract<SignInOutcome, { kind: "signedIn" | "unavailable" }>;

/** Somebody else signed in to an Account; `existing` is the Account that user already has. */
export interface OtherUser {
  displayName: string;
  existing: Account | null;
}

/**
 * The form the sign-in shows. `password`: username and password, for Paperless-AI also the device
 * name. `code`: the two-factor code. `apiKey`: a pasted personal API Key (Paperless-AI).
 * `apiToken`: a pasted API Token (Paperless-ngx), for users without a password (single sign-on).
 * `browser`: single sign-on goes on in the system browser, and the app waits for it.
 */
export type SignInStep = "password" | "code" | "apiKey" | "apiToken" | "browser";

/** The device name the Instance accepts at most. */
export const DEVICE_NAME_MAX_LENGTH = 60;

/** A message under the sign-in form: the Instance's own text, or an i18n key with its values. */
export type SignInMessage = { text: string } | { key: string; values?: Record<string, string> };

/** Failures where the Instance's own message says best what went wrong. */
const SERVER_TEXT: ReadonlySet<SignInFailure> = new Set([
  "wrongCredentials",
  "wrongCode",
  "passwordLoginDisabled",
  "forbidden",
]);

/** The i18n key of the message shown for each failure without a server text. */
const FAILURE_KEYS: Record<SignInFailure, string> = {
  wrongCredentials: "signin_error_wrong_credentials",
  wrongCode: "signin_error_wrong_code",
  ticketExpired: "signin_error_ticket_expired",
  passwordLoginDisabled: "signin_error_password_login_disabled",
  forbidden: "signin_error_forbidden",
  rateLimited: "signin_error_rate_limited",
  unreachable: "signin_error_unreachable",
  refused: "signin_error_refused",
  invalidKey: "signin_error_invalid_key",
  notPersonalKey: "signin_error_not_personal_key",
  keyringUnavailable: "signin_error_keyring_unavailable",
  invalidToken: "signin_error_invalid_token",
  ngxVersionTooOld: "signin_error_ngx_version_too_old",
  hostNotAllowed: "signin_error_host_not_allowed",
  proxyRefused: "connect_proxy_answers",
  clientCertificateMissing: CERTIFICATE_MESSAGES.missing,
  clientCertificateRefused: CERTIFICATE_MESSAGES.refused,
  clientCertificateExpired: CERTIFICATE_MESSAGES.expired,
  certificateGone: "connect_certificate_gone",
  storedOptionsUnavailable: "connect_stored_options_unavailable",
  ssoCancelled: "signin_error_sso_cancelled",
  ssoRefused: "signin_error_sso_refused",
  ssoProviderUnreachable: "signin_error_sso_provider",
  ssoExpired: "signin_error_sso_expired",
  ssoProviderRefused: "signin_error_sso_provider_refused",
  ssoTokenRefused: "signin_error_sso_token_refused",
  ssoNoAccount: "signin_error_sso_no_account",
  browserUnavailable: "signin_error_sso_browser",
  other: "signin_error_other",
};

/** Paperless-ngx: the failures with a text of their own there. */
const NGX_FAILURE_KEYS: Partial<Record<SignInFailure, string>> = {
  wrongCredentials: "signin_error_wrong_credentials_ngx",
  ssoProviderUnreachable: "signin_error_sso_provider_ngx",
  browserUnavailable: "signin_error_sso_browser_ngx",
};

/** Paperless-ngx: failures after which the API Token is the way in. */
const NEEDS_API_TOKEN: ReadonlySet<SignInFailure> = new Set([
  "wrongCredentials",
  "ssoProviderUnreachable",
  "ssoProviderRefused",
  "ssoTokenRefused",
  "ssoNoAccount",
  "browserUnavailable",
  "other",
]);

/** Failures an administrator may have to solve by allowing the return address. */
const NEEDS_RETURN_ADDRESS: ReadonlySet<SignInFailure> = new Set([
  "ssoRefused",
  "ssoProviderRefused",
  "ssoTokenRefused",
]);

/** Failures the user answers with other options under "Advanced sign-in options". */
const NEEDS_OPTIONS: ReadonlySet<SignInFailure> = new Set([
  "proxyRefused",
  "clientCertificateMissing",
  "clientCertificateRefused",
  "clientCertificateExpired",
  "certificateGone",
]);

/** Failures whose `message` fills a value of the i18n text instead of replacing it. */
const MESSAGE_VALUES: Partial<Record<SignInFailure, string>> = {
  ngxVersionTooOld: "found",
  hostNotAllowed: "host",
  ssoRefused: "reason",
  ssoProviderRefused: "reason",
};

/** The desktop adapter ports SignInController uses. */
export type SignInControllerPorts = Pick<
  AccountPort,
  | "getDefaultDeviceName"
  | "signIn"
  | "signInWithCode"
  | "signInWithApiKey"
  | "signInWithApiToken"
  | "signInWithNgxPassword"
  | "waitForSingleSignOn"
  | "continueSingleSignOn"
  | "openSingleSignOnAgain"
  | "stopSingleSignOn"
  | "finishSingleSignOn"
  | "confirmSingleSignOn"
  | "getSingleSignOnAddress"
  | "acceptOtherUser"
  | "declineOtherUser"
  | "onOtherUserDeclined"
>;

/**
 * The sign-in form's logic: the password step, the two-factor code step, and what happens on
 * each answer. The password is kept only until the sign-in ends: Paperless-ngx wants it again
 * together with the two-factor code.
 */
export class SignInController {
  step = $state<SignInStep>("password");
  username = $state("");
  password = $state("");
  deviceName = $state("");
  code = $state("");
  apiKey = $state("");
  /** The pasted Paperless-ngx API Token; kept only until the request is answered. */
  apiToken = $state("");
  busy = $state(false);
  /** The browser is back, and the app gets its API Key: too late to stop waiting. */
  finishing = $state(false);
  /** The servers of the identity provider while the user checks them; the browser is not open yet. */
  providerHosts = $state.raw<string[] | null>(null);
  /** Where the browser returns to; empty until it is known. */
  returnAddress = $state("");
  failure = $state<{ reason: SignInFailure; message: string | null } | null>(null);
  /** The question whether to use the sign-in of another user than the Account's. */
  otherUser = $state.raw<OtherUser | null>(null);

  readonly #adapter: SignInControllerPorts;
  readonly #onSignedIn: (status: SignedIn) => void;
  /** The checked Instance the form signs in to; `null` until an address was checked. */
  #instance = $state<ConnectedInstance | null>(null);
  /** The options `#instance` was checked with. */
  #options: EnteredOptions | undefined;
  /** The Account the user signs in to again; without it they add one. */
  #accountId: number | undefined;
  #ticket: string | null = null;
  #url: string | null = null;
  /** Bumped on every request and reset; an answer for an older request is ignored. */
  #request = 0;

  constructor(adapter: SignInControllerPorts, onSignedIn: (status: SignedIn) => void = () => {}) {
    this.#adapter = adapter;
    this.#onSignedIn = onSignedIn;
  }

  /**
   * Closes the question about another user when the backend declined them, because an update
   * installs. Returns the function that stops listening.
   */
  watchDeclined(): () => void {
    return subscribeAll([this.#adapter.onOtherUserDeclined(() => (this.otherUser = null))]);
  }

  /** Asks for the return address and prefills the device name with `Paperless-AI Desktop (<host name>)`. */
  async load(): Promise<void> {
    if (this.returnAddress === "") {
      this.#adapter.getSingleSignOnAddress().then(
        (address) => (this.returnAddress = address),
        // The hint stays away without it.
        () => {},
      );
    }
    if (this.deviceName !== "") return;
    try {
      const name = await this.#adapter.getDefaultDeviceName();
      if (this.deviceName === "") this.deviceName = name;
    } catch {
      // The user can still type a device name.
    }
  }

  /** The form signs in to a Paperless-ngx Instance. */
  get isNgx(): boolean {
    return this.#instance?.instanceKind === "paperlessNgx";
  }

  get singleSignOn(): SingleSignOnOffer {
    return this.#instance?.singleSignOn ?? "notOffered";
  }

  /** The identity providers of a Paperless-ngx Instance; the user picks one. */
  get providers(): SignInProvider[] {
    return this.#instance?.providers ?? [];
  }

  /** Nobody can use a password at this Instance, but single sign-on works: the form asks for none. */
  get ssoOnly(): boolean {
    return this.singleSignOn === "offered" && this.#instance?.passwordSignIn === false;
  }

  get canSubmit(): boolean {
    switch (this.step) {
      case "browser":
        return false;
      case "apiToken":
        return this.canSubmitApiToken;
      case "password":
        return this.canSubmitPassword;
      case "apiKey":
        return this.canSubmitApiKey;
      case "code":
        return this.canSubmitCode;
    }
  }

  get canSubmitPassword(): boolean {
    return !this.busy && this.username.trim() !== "" && this.password !== "";
  }

  get canSubmitCode(): boolean {
    return !this.busy && this.code.trim() !== "";
  }

  get canSubmitApiKey(): boolean {
    return !this.busy && this.apiKey.trim() !== "";
  }

  get canSubmitApiToken(): boolean {
    return !this.busy && this.apiToken.trim() !== "";
  }

  /** The Instance refuses password sign-in, or the browser does not work: offer the API Key instead. */
  get offersApiKey(): boolean {
    const reason = this.failure?.reason;
    return (
      !this.isNgx &&
      this.step === "password" &&
      (reason === "passwordLoginDisabled" || reason === "browserUnavailable")
    );
  }

  /** An administrator may have to allow the app: show the return address. */
  get showsReturnAddress(): boolean {
    if (this.returnAddress === "") return false;
    if (this.step === "browser") return !this.finishing && this.providerHosts === null;
    return this.failure !== null && NEEDS_RETURN_ADDRESS.has(this.failure.reason);
  }

  /** The password or single sign-on did not work out at Paperless-ngx: offer the API Token instead. */
  get offersApiToken(): boolean {
    const reason = this.failure?.reason;
    return this.isNgx && this.step !== "apiToken" && reason !== undefined && NEEDS_API_TOKEN.has(reason);
  }

  get needsOptions(): boolean {
    return this.failure !== null && NEEDS_OPTIONS.has(this.failure.reason);
  }

  get message(): SignInMessage | null {
    const failure = this.failure;
    if (!failure) return null;
    const ngxKey = this.isNgx ? NGX_FAILURE_KEYS[failure.reason] : undefined;
    if (ngxKey) return { key: ngxKey };
    if (failure.reason === "ssoRefused" && !failure.message) return { key: FAILURE_KEYS.forbidden };
    if (failure.message && SERVER_TEXT.has(failure.reason)) return { text: failure.message };
    const value = MESSAGE_VALUES[failure.reason];
    if (value) return { key: FAILURE_KEYS[failure.reason], values: { [value]: failure.message ?? "?" } };
    return { key: FAILURE_KEYS[failure.reason] };
  }

  setDeviceName(value: string): void {
    this.deviceName = value.slice(0, DEVICE_NAME_MAX_LENGTH);
  }

  /**
   * The checked Instance changed (`ConnectController` reports each check). A new or discarded
   * address cancels what belongs to the old one.
   */
  setInstance(instance: ConnectedInstance | null, options?: EnteredOptions): void {
    if ((instance?.url ?? null) !== (this.#instance?.url ?? null)) this.cancel();
    this.#instance = instance;
    this.#options = instance ? options : undefined;
    // A pasted credential of the other kind of Instance does not fit this one.
    if (instance && this.step === (this.isNgx ? "apiKey" : "apiToken")) this.backToPassword();
  }

  #target(url: string): SignInTarget {
    return { url, accountId: this.#accountId, options: this.#options };
  }

  /** Sends what the current form holds: API Token, password, API Key or two-factor code. */
  async submit(): Promise<void> {
    const url = this.#instance?.url ?? null;
    switch (this.step) {
      case "browser":
        return;
      case "apiToken":
        if (url) await this.#submitApiToken(url);
        return;
      case "code":
        if (this.isNgx && this.#ticket === null) {
          if (url) await this.#submitNgxPassword(url, this.code);
          return;
        }
        // The code goes to the address of the step before, kept with its ticket.
        await this.#submitCode();
        return;
      case "apiKey":
        if (url) await this.#submitApiKey(url);
        return;
      case "password":
        if (!url) return;
        if (this.isNgx) await this.#submitNgxPassword(url);
        else await this.#submitPassword(url);
    }
  }

  /**
   * Single sign-on: opens the browser and waits until it returns or the user stops waiting, then
   * signs in with what it brought. `provider`: the `id` of the chosen one, for Paperless-ngx. The user
   * then sees `providerHosts` first, and `continueInBrowser` opens the browser.
   */
  async signInWithBrowser(provider?: string): Promise<void> {
    const url = this.#instance?.url;
    if (!url || this.busy || this.singleSignOn !== "offered") return;
    this.backToPassword();
    this.step = "browser";
    this.busy = true;
    this.#url = url;
    const target = { ...this.#target(url), deviceName: this.deviceName, provider };
    await this.#useBrowser(() => this.#adapter.waitForSingleSignOn(target));
  }

  /** The user knows the servers of the identity provider: opens the browser there. */
  async continueInBrowser(): Promise<void> {
    if (this.providerHosts === null) return;
    this.providerHosts = null;
    await this.#useBrowser(() => this.#adapter.continueSingleSignOn());
  }

  async #useBrowser(call: () => Promise<BrowserAnswer>): Promise<void> {
    const request = this.#request;
    let answer: BrowserAnswer;
    try {
      answer = await call();
    } catch {
      answer = { kind: "failed", reason: "other", message: null };
    }
    if (request !== this.#request) return;
    if (answer.kind === "confirm") {
      this.providerHosts = answer.hosts;
      return;
    }
    let outcome: SignInOutcome | null = answer.kind === "failed" ? answer : null;
    if (answer.kind === "returned") {
      this.finishing = true;
      outcome = await this.#run(() => this.#adapter.finishSingleSignOn());
      // Meanwhile the user left for another address or Account.
      if (!outcome) return;
    }
    this.busy = false;
    this.backToPassword();
    if (outcome) this.#apply(outcome);
  }

  /** Opens the page the app waits for in the browser once more. */
  async openBrowserAgain(): Promise<void> {
    if (!this.waitsForBrowser) return;
    const request = this.#request;
    const opened = await this.#adapter.openSingleSignOnAgain().catch(() => false);
    if (request === this.#request && this.waitsForBrowser) {
      this.failure = opened ? null : { reason: "browserUnavailable", message: null };
    }
  }

  get waitsForBrowser(): boolean {
    return this.step === "browser" && !this.finishing;
  }

  /** Stops waiting for the browser; if it returns later, nothing happens. */
  stopWaiting(): void {
    if (this.waitsForBrowser) this.backToPassword();
  }

  /** Sends username and password to the Paperless-ngx Instance at `url`, in the code step with `code`. */
  async #submitNgxPassword(url: string, code?: string): Promise<void> {
    if (!this.canSubmit) return;
    const outcome = await this.#run(() =>
      this.#adapter.signInWithNgxPassword({
        ...this.#target(url),
        username: this.username,
        password: this.password,
        code,
      }),
    );
    if (outcome) this.#apply(outcome);
  }

  /** Sends username and password to the Instance at `url` (the checked, normalised address). */
  async #submitPassword(url: string): Promise<void> {
    if (!this.canSubmitPassword) return;
    this.#url = url;
    const outcome = await this.#run(() =>
      this.#adapter.signIn({
        ...this.#target(url),
        username: this.username,
        password: this.password,
        deviceName: this.deviceName,
      }),
    );
    if (outcome) this.#apply(outcome);
  }

  /** Sends the two-factor code with the ticket from the step before. */
  async #submitCode(): Promise<void> {
    if (!this.canSubmitCode || this.#ticket === null || this.#url === null) return;
    const ticket = this.#ticket;
    const url = this.#url;
    const entered = { ...this.#target(url), ticket, code: this.code };
    const outcome = await this.#run(() =>
      this.isNgx
        ? this.#adapter.confirmSingleSignOn(entered)
        : this.#adapter.signInWithCode({ ...entered, deviceName: this.deviceName }),
    );
    if (outcome) this.#apply(outcome);
  }

  /** Signs in with the pasted API Key at `url`; the key is checked before it is saved. */
  async #submitApiKey(url: string): Promise<void> {
    if (!this.canSubmitApiKey) return;
    const outcome = await this.#run(() =>
      this.#adapter.signInWithApiKey({ ...this.#target(url), apiKey: this.apiKey }),
    );
    if (outcome) this.#apply(outcome);
  }

  /** Signs in to the Paperless-ngx Instance at `url` with the pasted API Token. */
  async #submitApiToken(url: string): Promise<void> {
    if (!this.canSubmitApiToken) return;
    const outcome = await this.#run(() =>
      this.#adapter.signInWithApiToken({ ...this.#target(url), apiToken: this.apiToken }),
    );
    if (outcome) this.#apply(outcome);
  }

  /** Adds the other user as a new Account, or signs in to the one they already have. */
  async acceptOtherUser(): Promise<void> {
    if (!this.otherUser || this.busy) return;
    const outcome = await this.#run(() => this.#adapter.acceptOtherUser());
    this.otherUser = null;
    if (outcome) this.#apply(outcome);
  }

  /** Forgets the sign-in of the other user; the form is there for the Account's own user. */
  async declineOtherUser(): Promise<void> {
    if (!this.otherUser || this.busy) return;
    this.busy = true;
    try {
      await this.#adapter.declineOtherUser();
    } catch {
      // Nothing was saved, so there is nothing to undo in the app.
    }
    this.busy = false;
    this.otherUser = null;
  }

  /** Switches to pasting an API Key. */
  useApiKey(): void {
    this.backToPassword();
    this.step = "apiKey";
  }

  /** Switches to pasting an API Token. */
  useApiToken(): void {
    this.backToPassword();
    this.step = "apiToken";
  }

  /** Switches from the API Key or API Token back to username and password. */
  usePassword(): void {
    this.backToPassword();
  }

  /** Leaves the code, API Key, API Token or browser step; the user starts the sign-in again. */
  backToPassword(): void {
    // The backend must not go on waiting for a sign-in the window has given up.
    if (this.waitsForBrowser && this.busy) this.#adapter.stopSingleSignOn().catch(() => {});
    this.finishing = false;
    this.providerHosts = null;
    this.#request += 1;
    this.busy = false;
    this.step = "password";
    this.password = "";
    this.code = "";
    this.apiKey = "";
    this.apiToken = "";
    this.#ticket = null;
    this.failure = null;
  }

  /**
   * Forgets everything the user typed, for the next sign-in: to the Account `accountId` again, or
   * to add one. An open question about another user counts as declined.
   */
  reset(accountId?: number): void {
    if (this.otherUser) {
      this.otherUser = null;
      // Nothing was saved, so there is nothing to undo in the app when this fails.
      this.#adapter.declineOtherUser().catch(() => {});
    }
    this.#accountId = accountId;
    this.backToPassword();
    this.username = "";
  }

  /**
   * The checked address changed or was discarded: drop any answer still on its way, forget the
   * old address's refusal and leave the code step, whose ticket belongs to the old address, and the
   * browser step.
   */
  cancel(): void {
    if (this.step === "code" || this.step === "browser") this.backToPassword();
    this.#request += 1;
    this.busy = false;
    this.failure = null;
  }

  async #run(call: () => Promise<SignInOutcome>): Promise<SignInOutcome | null> {
    const request = ++this.#request;
    this.busy = true;
    this.failure = null;
    let outcome: SignInOutcome;
    try {
      outcome = await call();
    } catch {
      outcome = { kind: "failed", reason: "other", message: null };
    }
    if (request !== this.#request) return null;
    this.busy = false;
    return outcome;
  }

  #apply(outcome: SignInOutcome): void {
    switch (outcome.kind) {
      case "signedIn":
      case "unavailable":
        // Clears password, code and key and leaves the form at the password step for the next
        // sign-in (after signing out); the username stays.
        this.backToPassword();
        this.#onSignedIn(outcome);
        return;
      case "otherUser":
        this.backToPassword();
        this.username = "";
        this.otherUser = { displayName: outcome.displayName, existing: outcome.existing };
        return;
      case "twoFactor":
        this.#ticket = outcome.ticket;
        this.code = "";
        this.step = "code";
        return;
      case "codeRequired":
        this.code = "";
        this.step = "code";
        return;
      case "failed":
        // Paperless-ngx takes a code only once, and it may have taken this one before a later
        // step failed: the next attempt needs a new one.
        if (this.isNgx) this.code = "";
        // In the code step, `wrongCredentials` means Paperless-ngx no longer takes the password, and
        // `ssoExpired` that the single sign-on no longer waits for the code.
        if (
          outcome.reason === "ticketExpired" ||
          (this.step === "code" && (outcome.reason === "wrongCredentials" || outcome.reason === "ssoExpired"))
        ) {
          this.backToPassword();
        } else if (outcome.reason === "wrongCode") {
          this.code = "";
        } else if (outcome.reason === "wrongCredentials") {
          this.password = "";
        } else if (outcome.reason === "invalidKey" || outcome.reason === "notPersonalKey") {
          this.apiKey = "";
        } else if (outcome.reason === "invalidToken") {
          this.apiToken = "";
        }
        this.failure = { reason: outcome.reason, message: outcome.message };
    }
  }
}
