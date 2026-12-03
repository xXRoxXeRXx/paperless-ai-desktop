import type { Account, DesktopAdapter } from "../tauri/desktop-adapter";

/** `loading` until the keyring has been read; then the connect screen or the main window. */
export type AppView = "loading" | "connect" | "main";

/** Which screen the app shows: the connect screen until an Account is signed in. */
export class AppController {
  account = $state<Account | null>(null);
  loaded = $state(false);

  readonly #adapter: DesktopAdapter;

  constructor(adapter: DesktopAdapter) {
    this.#adapter = adapter;
  }

  get view(): AppView {
    if (!this.loaded) return "loading";
    return this.account ? "main" : "connect";
  }

  /** Reads the Account from the keyring, so a signed-in user lands in the main window. */
  async load(): Promise<void> {
    let account: Account | null = null;
    try {
      account = await this.#adapter.getAccount();
    } catch {
      // An unreadable keyring means: sign in again.
    }
    // A sign-in that finished while the keyring was read wins.
    if (!this.account) this.account = account;
    this.loaded = true;
  }

  signedIn(account: Account): void {
    this.account = account;
    this.loaded = true;
  }
}
