import { AccountSession, type AccountSessionPorts } from "../accounts/account-session.svelte";
import { AccountSetup, type AccountSetupPorts } from "../accounts/account-setup.svelte";
import type { SignedIn } from "../connect/sign-in-controller.svelte";
import type { AccountEntry, AccountPort } from "../tauri/desktop-adapter";
import { subscribeAll } from "../tauri/subscriptions";

/**
 * `loading` until the Accounts have been read; then the connect screen, the steps after a new Account
 * signed in, or the main window.
 */
export type AppView = "loading" | "connect" | "setup" | "main";

/** What the main window shows: the selected Account, or a page of the app itself. */
export type AppPage = "account" | "settings" | "info";

/** The desktop adapter ports AppController uses. */
export type AppControllerPorts = AccountSessionPorts &
  AccountSetupPorts &
  Pick<AccountPort, "listAccounts" | "onAccountsChanged">;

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
  /** The steps after a new Account signed in. */
  setup = $state.raw<AccountSetup | null>(null);
  /** The user added an Account that was there already: its tab says so, until it is left. */
  alreadyAdded = $state(false);

  readonly #adapter: AppControllerPorts;
  #selectedId = $state<number | null>(null);
  /** The Account the user signs in to again; `null` while they add one. */
  #signingInTo: number | null = null;
  /** Counts reads, sign-ins and removals: a list read before a later one is out of date. */
  #generation = 0;
  /** The latest read has not answered yet. */
  #reading = false;

  constructor(adapter: AppControllerPorts) {
    this.#adapter = adapter;
  }

  get view(): AppView {
    if (!this.loaded) return "loading";
    if (this.setup) return "setup";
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
    this.alreadyAdded = false;
  }

  openPage(page: Exclude<AppPage, "account">): void {
    this.page = page;
    this.alreadyAdded = false;
  }

  /** Opens the connect screen, to add an Account or to sign in to the Account `id` again. */
  openSignIn(id: number | null = null): void {
    this.#signingInTo = id;
    this.signingIn = true;
  }

  /** Leaves the connect screen for the Account that was open before. */
  cancelSignIn(): void {
    this.signingIn = false;
  }

  /**
   * Takes the result of a sign-in: the Account is there, and its tab opens, for a new one after the
   * setup steps.
   */
  signedIn({ kind, account, added }: SignedIn): void {
    this.#generation += 1;
    const entry: AccountEntry = { account, state: kind, signedIn: true };
    const known = this.sessions.find((session) => session.id === account.id);
    if (known) {
      known.update(entry);
      known.clearFailures();
    } else this.sessions = [...this.sessions, this.#newSession(entry)];
    this.loaded = true;
    this.signingIn = false;
    this.openAccount(account.id);
    this.alreadyAdded = !added && account.id !== this.#signingInTo;
    // Without its database, neither step could work.
    if (added && kind === "signedIn") this.#startSetup(account.id);
    // The read this made out of date may have been due to a change of another Account.
    if (this.#reading) void this.load();
  }

  #newSession(entry: AccountEntry): AccountSession {
    return new AccountSession(this.#adapter, entry, () => this.#removed(entry.account.id));
  }

  /** The Account `id` was removed: its tab goes. The backend's event may have said so before. */
  #removed(id: number): void {
    this.#generation += 1;
    this.#setSessions(this.sessions.filter((session) => session.id !== id));
    if (this.#reading) void this.load();
  }

  /** Shows `next`. When the open Account is not in it any more, its neighbour opens. */
  #setSessions(next: AccountSession[]): void {
    const open = this.selected;
    if (open && !next.includes(open)) {
      const index = this.sessions.indexOf(open);
      const after = this.sessions.slice(index + 1).find((session) => next.includes(session));
      const before = this.sessions.slice(0, index).findLast((session) => next.includes(session));
      this.#selectedId = (after ?? before)?.id ?? null;
      this.alreadyAdded = false;
    }
    for (const session of this.sessions) if (!next.includes(session)) session.stop();
    this.sessions = next;
  }

  #startSetup(id: number): void {
    const session = this.sessions.find((candidate) => candidate.id === id);
    if (!session) return;
    const others = this.sessions.filter((other) => other !== session);
    this.setup = new AccountSetup(this.#adapter, session, others, () => (this.setup = null));
  }

  /** An Account that is shown already keeps its session, and with it what its screens show. */
  #show(entries: AccountEntry[]): void {
    const known = new Map(this.sessions.map((session) => [session.id, session]));
    this.#setSessions(
      entries.map((entry) => {
        const session = known.get(entry.account.id);
        if (!session) return this.#newSession(entry);
        session.update(entry);
        return session;
      }),
    );
  }
}
