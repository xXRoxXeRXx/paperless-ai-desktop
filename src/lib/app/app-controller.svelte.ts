import type { Account, AccountPort, AccountStatus } from "../tauri/desktop-adapter";
import { subscribeAll } from "../tauri/subscriptions";

/**
 * `loading` until the keyring has been read; then the connect screen, the main window, or the
 * message that the signed-in Account's database cannot be opened.
 */
export type AppView = "loading" | "connect" | "main" | "unavailable";

/** The desktop adapter ports AppController uses. */
export type AppControllerPorts = Pick<AccountPort, "getAccount" | "signOut" | "onAccountChanged">;

/**
 * Which screen the app shows, and the Account around it: the connect screen until an Account is
 * signed in, and signing out.
 */
export class AppController {
  account = $state<Account | null>(null);
  /** Signed in, but this Account's database cannot be opened. */
  unavailableAccount = $state<Account | null>(null);
  loaded = $state(false);
  signingOut = $state(false);
  /** The last sign-out did not work: the keyring kept the credentials. */
  signOutFailed = $state(false);
  /** The connect screen is open while another Account is signed in. */
  canCancelSignIn = $state(false);

  readonly #adapter: AppControllerPorts;

  constructor(adapter: AppControllerPorts) {
    this.#adapter = adapter;
  }

  get view(): AppView {
    if (!this.loaded) return "loading";
    if (this.unavailableAccount) return "unavailable";
    return this.account ? "main" : "connect";
  }

  /** Reads the Account from the keyring, so a signed-in user lands in the main window. */
  async load(): Promise<void> {
    let status: AccountStatus = { kind: "signedOut" };
    try {
      status = await this.#adapter.getAccount();
    } catch {
      // An unreadable keyring means: sign in again.
    }
    // A sign-in that finished while the keyring was read wins.
    if (!this.account && !this.unavailableAccount) this.apply(status);
    this.loaded = true;
  }

  /**
   * Follows the backend: a keyring that was locked at start is unlocked, so an Account is signed in
   * after all. Returns a function that stops it.
   */
  watchChanges(): () => void {
    return subscribeAll([this.#adapter.onAccountChanged(() => void this.load())]);
  }

  /** Takes the result of a sign-in or of reading the keyring. */
  apply(status: AccountStatus): void {
    this.loaded = true;
    this.signOutFailed = false;
    this.canCancelSignIn = false;
    this.account = status.kind === "signedIn" ? status.account : null;
    this.unavailableAccount = status.kind === "unavailable" ? status.account : null;
  }

  /** Signs the shown Account out. The window then shows another Account that is still signed in. */
  async signOut(): Promise<void> {
    const next = await this.#signOutShown();
    if (next) this.apply(next);
  }

  /**
   * Signs the shown Account out to sign in again, or to its Paperless-ngx: opens the connect screen,
   * also when another Account is still signed in (`cancelSignIn` goes there).
   */
  async signInAgain(): Promise<void> {
    const next = await this.#signOutShown();
    if (!next) return;
    this.apply({ kind: "signedOut" });
    this.canCancelSignIn = next.kind !== "signedOut";
  }

  /** Leaves the connect screen for the Account that is still signed in. */
  async cancelSignIn(): Promise<void> {
    if (!this.canCancelSignIn) return;
    try {
      const status = await this.#adapter.getAccount();
      // A sign-in that finished meanwhile wins.
      if (this.canCancelSignIn) this.apply(status);
    } catch {
      // The connect screen stays; the user can try again.
    }
  }

  /**
   * Signs the shown Account out and answers what the backend shows now. `null` when it did not work:
   * then the Account is still signed in, the window keeps showing what the backend does, and
   * `signOutFailed` says so.
   */
  async #signOutShown(): Promise<AccountStatus | null> {
    const id = (this.account ?? this.unavailableAccount)?.id;
    if (this.signingOut || id === undefined) return null;
    this.signingOut = true;
    this.signOutFailed = false;
    let failed = false;
    try {
      await this.#adapter.signOut(id);
    } catch {
      failed = true;
    }
    let status: AccountStatus | null;
    try {
      status = await this.#adapter.getAccount();
    } catch {
      // Unknown: after a sign-out sign in again, as at start; else what is shown stays.
      status = failed ? null : { kind: "signedOut" };
    }
    this.signingOut = false;
    if (!failed) return status;
    if (status) this.apply(status);
    this.signOutFailed = this.view !== "connect";
    return null;
  }
}
