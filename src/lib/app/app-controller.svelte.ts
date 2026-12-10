import type { Account, AccountPort, AccountStatus } from "../tauri/desktop-adapter";

/** `loading` until the keyring has been read; then the connect screen or the main window. */
export type AppView = "loading" | "connect" | "main";

/** The desktop adapter ports AppController uses. */
export type AppControllerPorts = Pick<AccountPort, "getAccount" | "resetSyncHistory" | "signOut">;

/**
 * Which screen the app shows, and the Account around it: the connect screen until an Account is
 * signed in, the question whether to reset the sync history when the Account is a different one,
 * and signing out.
 */
export class AppController {
  account = $state<Account | null>(null);
  /** Signed in to a different Account; the reset question is open. */
  pendingAccount = $state<Account | null>(null);
  loaded = $state(false);
  /** Resetting or cancelling is running. */
  resolving = $state(false);
  /** The reset failed; the question stays open. */
  resetFailed = $state(false);
  signingOut = $state(false);

  readonly #adapter: AppControllerPorts;

  constructor(adapter: AppControllerPorts) {
    this.#adapter = adapter;
  }

  get view(): AppView {
    if (!this.loaded) return "loading";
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
    if (!this.account && !this.pendingAccount) this.apply(status);
    this.loaded = true;
  }

  /** Takes the result of a sign-in or of reading the keyring. */
  apply(status: AccountStatus): void {
    this.loaded = true;
    this.resetFailed = false;
    switch (status.kind) {
      case "signedIn":
        this.account = status.account;
        this.pendingAccount = null;
        return;
      case "accountChanged":
        this.account = null;
        this.pendingAccount = status.account;
        return;
      case "signedOut":
        this.account = null;
        this.pendingAccount = null;
    }
  }

  /** The user confirmed: forget the sync history and continue with the new Account. */
  async confirmReset(): Promise<void> {
    if (!this.pendingAccount || this.resolving) return;
    this.resolving = true;
    this.resetFailed = false;
    try {
      const account = await this.#adapter.resetSyncHistory();
      this.apply({ kind: "signedIn", account });
    } catch {
      this.resetFailed = true;
    } finally {
      this.resolving = false;
    }
  }

  /** The user cancelled: sign-in is aborted, the new key is revoked and removed. */
  async cancelReset(): Promise<void> {
    if (!this.pendingAccount || this.resolving) return;
    this.resolving = true;
    await this.#signOut();
    this.resolving = false;
  }

  async signOut(): Promise<void> {
    if (this.signingOut) return;
    this.signingOut = true;
    await this.#signOut();
    this.signingOut = false;
  }

  async #signOut(): Promise<void> {
    try {
      await this.#adapter.signOut();
    } catch {
      // Signing out removes the local credentials even when the Instance cannot be told.
    }
    this.apply({ kind: "signedOut" });
  }
}
