import type { AccountSession } from "../accounts/account-session.svelte";
import type { AppController } from "../app/app-controller.svelte";
import type { AccountPorts, AppPort, SendReport, SyncStatus } from "../tauri/desktop-adapter";
import { subscribeAll } from "../tauri/subscriptions";

/** The desktop adapter ports SendController uses. */
export type SendControllerPorts = Pick<AppPort, "takeFilesToSend" | "onFilesToSend"> & {
  forAccount(accountId: number): Pick<AccountPorts, "sendFiles">;
};

/** What the dialog shows. */
export type SendView =
  /** No Account is signed in: nothing can be sent. */
  | { kind: "noAccount" }
  /** Several Accounts are signed in: which one? */
  | { kind: "choose" }
  | { kind: "sending"; session: AccountSession }
  /** The files could not be queued; they are still there for another try. */
  | { kind: "failed"; session: AccountSession }
  | { kind: "done"; session: AccountSession; report: SendReport };

/** While an Account is in one of these states, its files stay in the queue. */
const HELD_UP: ReadonlySet<SyncStatus> = new Set([
  "paused",
  "offline",
  "httpRefused",
  "signInRequired",
  "companionMode",
]);

/**
 * Files the user sends from the file manager: with one signed-in Account they go to it at once, with
 * several the user chooses. The dialog then says what became of them.
 */
export class SendController {
  view = $state.raw<SendView | null>(null);
  /** The files that are not sent yet. */
  paths = $state.raw<string[]>([]);
  /** The chosen Account. */
  accountId = $state<number | null>(null);

  readonly #adapter: SendControllerPorts;
  readonly #app: Pick<AppController, "loaded" | "sessions" | "selected" | "openAccount">;

  constructor(
    adapter: SendControllerPorts,
    app: Pick<AppController, "loaded" | "sessions" | "selected" | "openAccount">,
  ) {
    this.#adapter = adapter;
    this.#app = app;
  }

  /** The Accounts files can be sent to. */
  get accounts(): AccountSession[] {
    return this.#app.sessions.filter((session) => session.state === "signedIn");
  }

  /** The state that holds the files up in the queue; `null` while they are uploaded right away. */
  get heldUpBy(): SyncStatus | null {
    if (this.view?.kind !== "done" || this.view.report.queued === 0) return null;
    const { status } = this.view.session.syncStatus;
    return status && HELD_UP.has(status) ? status : null;
  }

  /** Follows the file manager. Returns a function that stops it. */
  watch(): () => void {
    return subscribeAll([this.#adapter.onFilesToSend(() => void this.check())]);
  }

  /** Takes the files the user sent. Before the Accounts are known they stay in the backend. */
  async check(): Promise<void> {
    if (!this.#app.loaded) return;
    let paths: string[];
    try {
      paths = await this.#adapter.takeFilesToSend();
    } catch {
      return;
    }
    if (paths.length === 0) return;
    this.paths = [...new Set([...this.paths, ...paths])];
    // Files that arrive while others are being sent follow once those are done.
    if (this.view?.kind !== "sending") await this.#begin();
  }

  async #begin(): Promise<void> {
    const { accounts } = this;
    if (accounts.length === 0) {
      this.view = { kind: "noAccount" };
    } else if (accounts.length === 1) {
      await this.#send(accounts[0]);
    } else {
      // The choice stays when more files arrive while the question is open.
      if (!accounts.some(({ id }) => id === this.accountId)) {
        const { selected } = this.#app;
        this.accountId = (selected && accounts.includes(selected) ? selected : accounts[0]).id;
      }
      this.view = { kind: "choose" };
    }
  }

  /** The user chose the Account. */
  async confirm(): Promise<void> {
    if (this.view?.kind !== "choose") return;
    const session = this.accounts.find(({ id }) => id === this.accountId);
    // Signed out while the question was open: asks again.
    await (session ? this.#send(session) : this.#begin());
  }

  async retry(): Promise<void> {
    if (this.view?.kind === "failed") await this.#send(this.view.session);
  }

  /**
   * Closes the dialog. Files the user did not send after all are dropped; those that arrived while
   * others were being sent get their question now.
   */
  close(): void {
    if (this.view?.kind === "sending") return;
    const next = this.view?.kind === "done" ? this.paths : [];
    this.view = null;
    this.paths = next;
    this.accountId = null;
    if (next.length > 0) void this.#begin();
  }

  async #send(session: AccountSession): Promise<void> {
    const { paths } = this;
    this.paths = [];
    this.view = { kind: "sending", session };
    const total: SendReport = { queued: 0, alreadySynchronized: 0, refused: [] };
    for (let next = paths; next.length > 0; ) {
      let report: SendReport;
      try {
        report = await this.#adapter.forAccount(session.id).sendFiles(next);
      } catch {
        this.paths = [...next, ...this.paths];
        this.view = { kind: "failed", session };
        return;
      }
      total.queued += report.queued;
      total.alreadySynchronized += report.alreadySynchronized;
      total.refused.push(...report.refused);
      // With a choice of Accounts, files that arrived meanwhile get a question of their own (`close`).
      if (this.accounts.length > 1) break;
      next = this.paths;
      this.paths = [];
    }
    this.view = { kind: "done", session, report: total };
    this.#app.openAccount(session.id);
    // Sending may have put Failed Synchronizations back into the queue.
    void session.problems.load();
    void session.folders.load();
  }
}
