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
    this.account = status.kind === "signedIn" ? status.account : null;
    this.unavailableAccount = status.kind === "unavailable" ? status.account : null;
  }

  async signOut(): Promise<void> {
    const id = (this.account ?? this.unavailableAccount)?.id;
    if (this.signingOut || id === undefined) return;
    this.signingOut = true;
    let status: AccountStatus = { kind: "signedOut" };
    try {
      await this.#adapter.signOut(id);
      // Another Account may still be signed in.
      status = await this.#adapter.getAccount();
    } catch {
      // The keyring failed, not the Instance (that is ignored): sign in again, as at start.
    }
    this.apply(status);
    this.signingOut = false;
  }
}
