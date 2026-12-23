import { AccountSession, type AccountSessionPorts } from "../accounts/account-session.svelte";
import type { SignedIn } from "../connect/sign-in-controller.svelte";
import type { AccountEntry, AccountPort } from "../tauri/desktop-adapter";
import { subscribeAll } from "../tauri/subscriptions";

/** `loading` until the Accounts have been read; then the connect screen or the main window. */
export type AppView = "loading" | "connect" | "main";

/** What the main window shows: the selected Account, or a page of the app itself. */
export type AppPage = "account" | "settings" | "info";

/** The desktop adapter ports AppController uses. */
export type AppControllerPorts = AccountSessionPorts & Pick<AccountPort, "listAccounts" | "onAccountsChanged">;

/**
 * The Accounts of the window and which screen it shows: the connect screen while there is no Account
 * or the user adds one, otherwise the main window with one Account or a page of the app.
 */
export class AppController {
  /** In the order they were added. */
  sessions = $state.raw<AccountSession[]>([]);
  loaded = $state(false);
  page = $state<AppPage>("account");
  /** The connect screen is open although there are Accounts. */
  signingIn = $state(false);

  readonly #adapter: AppControllerPorts;
  #selectedId = $state<number | null>(null);
  /** Counts reads and sign-ins: a list read before a later one is out of date. */
  #generation = 0;
  /** The latest read has not answered yet. */
  #reading = false;

  constructor(adapter: AppControllerPorts) {
    this.#adapter = adapter;
  }

  get view(): AppView {
    if (!this.loaded) return "loading";
    return this.signingIn || this.sessions.length === 0 ? "connect" : "main";
  }

  /** The selected Account: the first one until the user opens another. */
  get selected(): AccountSession | null {
    return this.sessions.find((session) => session.id === this.#selectedId) ?? this.sessions[0] ?? null;
  }

  get canCancelSignIn(): boolean {
    return this.signingIn && this.sessions.length > 0;
  }

  /** Reads the Accounts. */
  async load(): Promise<void> {
    const generation = ++this.#generation;
    this.#reading = true;
    let entries: AccountEntry[] | null = null;
    try {
      entries = await this.#adapter.listAccounts();
    } catch {
      // What is shown stays; without any Account that is the connect screen.
    }
    if (generation !== this.#generation) return;
    this.#reading = false;
    if (entries) this.#show(entries);
    this.loaded = true;
  }

  /**
   * Follows the backend: a keyring that was locked at start is unlocked, so Accounts are signed in
   * after all. Returns a function that stops it, and following the Accounts.
   */
  watchChanges(): () => void {
    const stop = subscribeAll([this.#adapter.onAccountsChanged(() => void this.load())]);
    return () => {
      stop();
      for (const session of this.sessions) session.stop();
    };
  }

  /** Opens an Account's tab. */
  openAccount(id: number): void {
    this.#selectedId = id;
    this.page = "account";
  }

  openPage(page: Exclude<AppPage, "account">): void {
    this.page = page;
  }

  /** Opens the connect screen, to add an Account or to sign in to one again. */
  openSignIn(): void {
    this.signingIn = true;
  }

  /** Leaves the connect screen for the Account that was open before. */
  cancelSignIn(): void {
    this.signingIn = false;
  }

  /** Takes the result of a sign-in: the Account is there, and its tab opens. */
  signedIn({ kind, account }: SignedIn): void {
    this.#generation += 1;
    const entry: AccountEntry = { account, state: kind, signedIn: true };
    const known = this.sessions.find((session) => session.id === account.id);
    if (known) known.update(entry);
    else this.sessions = [...this.sessions, new AccountSession(this.#adapter, entry)];
    this.loaded = true;
    this.signingIn = false;
    this.openAccount(account.id);
    // The read this made out of date may have been due to a change of another Account.
    if (this.#reading) void this.load();
  }

  /** An Account that is shown already keeps its session, and with it what its screens show. */
  #show(entries: AccountEntry[]): void {
    const before = new Map(this.sessions.map((session) => [session.id, session]));
    this.sessions = entries.map((entry) => {
      const session = before.get(entry.account.id);
      if (!session) return new AccountSession(this.#adapter, entry);
      before.delete(entry.account.id);
      session.update(entry);
      return session;
    });
    for (const gone of before.values()) gone.stop();
  }
}
