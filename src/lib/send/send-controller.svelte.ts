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
  /** There are several Accounts: which one? */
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
  "proxyRefused",
  "clientCertificateMissing",
  "clientCertificateRefused",
  "clientCertificateExpired",
  "signInRequired",
  "companionMode",
]);

/**
 * Files the user sends from the file manager: with a single Account they go to it at once, with
 * several the user chooses, also when only one of them is signed in: the files may be meant for
 * another one. The dialog then says what became of them.
 */
export class SendController {
  view = $state.raw<SendView | null>(null);
  /** The files the dialog is about, until they are sent. */
  paths = $state.raw<string[]>([]);
  /** Files that arrived while the dialog was about others that must not be mixed with them. */
  #arrived: string[] = [];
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

  /** Every Account, for the question; files can be sent only to those that are signed in. */
  get accounts(): AccountSession[] {
    return this.#app.sessions;
  }

  get #signedIn(): AccountSession[] {
    return this.accounts.filter((session) => session.state === "signedIn");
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
    this.#arrived = [...new Set([...this.#arrived, ...paths])];
    const { view } = this;
    // They wait while others are sent or need another try, and until the user has read which files
    // were not sent: that is shown nowhere else.
    if (view?.kind === "sending" || view?.kind === "failed") return;
    if (view?.kind === "done" && view.report.refused.length > 0) return;
    // Nothing is decided yet: one question for all.
    this.#arrived = [...new Set([...this.paths, ...this.#arrived])];
    await this.#next();
  }

  async #begin(): Promise<void> {
    const accounts = this.#signedIn;
    if (accounts.length === 0) {
      this.view = { kind: "noAccount" };
    } else if (this.accounts.length === 1) {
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
    const session = this.#signedIn.find(({ id }) => id === this.accountId);
    // Signed out while the question was open: asks again.
    await (session ? this.#send(session) : this.#begin());
  }

  async retry(): Promise<void> {
    if (this.view?.kind === "failed") await this.#send(this.view.session);
  }

  /**
   * Closes the dialog. Files the user did not send after all are dropped; those that arrived while
   * the dialog was about others get their turn now.
   */
  close(): void {
    if (this.view?.kind === "sending") return;
    this.view = null;
    this.paths = [];
    this.accountId = null;
    void this.#next();
  }

  async #send(session: AccountSession): Promise<void> {
    this.view = { kind: "sending", session };
    let report: SendReport;
    try {
      report = await this.#adapter.forAccount(session.id).sendFiles(this.paths);
    } catch {
      this.view = { kind: "failed", session };
      return;
    }
    this.paths = [];
    this.view = { kind: "done", session, report };
    this.#app.openAccount(session.id);
    // Sending may have put Failed Synchronizations back into the queue.
    void session.problems.load();
    void session.folders.load();
    // With several Accounts the question for the next files waits until this result was read.
    if (this.#app.sessions.length === 1 && report.refused.length === 0) await this.#next();
  }

  /** Goes on with the files that arrived meanwhile, if any. */
  async #next(): Promise<void> {
    if (this.#arrived.length === 0) return;
    this.paths = this.#arrived;
    this.#arrived = [];
    await this.#begin();
  }
}
