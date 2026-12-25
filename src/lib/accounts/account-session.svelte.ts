import { ActivityController } from "../activity/activity-controller.svelte";
import { WatchedFoldersController } from "../folders/watched-folders-controller.svelte";
import { InstanceController } from "../instance/instance-controller.svelte";
import { ProblemsController } from "../problems/problems-controller.svelte";
import { SyncStatusController, type StatusView } from "../sync/sync-status-controller.svelte";
import type { Account, AccountEntry, AccountPort, AccountPorts, AccountState } from "../tauri/desktop-adapter";

/** The desktop adapter ports AccountSession uses. */
export type AccountSessionPorts = Pick<
  AccountPort,
  "signOut" | "removeAccount" | "renameAccount" | "listProxyHeaderNames"
> & {
  forAccount(accountId: number): AccountPorts;
};

/**
 * The state of an Account in one word, for its tab: that of its Synchronization, unless something
 * needs the user. `problems`: idle, but Failed Synchronizations are waiting.
 */
export type AccountStatusKind = StatusView["kind"] | "problems" | "unavailable";

/**
 * One Account in the window, from the start of the app on: what its screens show and what its tab
 * says. It follows the Account also while another tab is open, so running progress is there when
 * the user comes back, and nothing read for one Account can show up in another.
 */
export class AccountSession {
  readonly id: number;
  account = $state() as Account;
  state = $state() as AccountState;
  /** There are credentials for it, also while its database cannot be opened. */
  signedIn = $state(false);
  signingOut = $state(false);
  /** The last sign-out did not work: the keyring kept the credentials. */
  signOutFailed = $state(false);
  /** Signing out of Paperless-ngx waits for this question: its API Token stays valid there. */
  confirmingSignOut = $state(false);
  /** The question whether to remove the Account is open, also while the removal runs. */
  confirmingRemoval = $state(false);
  removing = $state(false);
  /** The last removal did not work: the Account is still there. */
  removeFailed = $state(false);
  /** The names of its Proxy Headers; read when the Account page opens. */
  proxyHeaderNames = $state.raw<string[]>([]);

  readonly folders: WatchedFoldersController;
  readonly instance: InstanceController;
  readonly syncStatus: SyncStatusController;
  readonly problems: ProblemsController;
  readonly activity: ActivityController;

  readonly #adapter: AccountSessionPorts;
  readonly #onRemoved: () => void;
  /** Stops following the Account; `null` while it is not followed. */
  #unfollow: (() => void) | null = null;

  /** `onRemoved` is called once the backend has forgotten the Account. */
  constructor(adapter: AccountSessionPorts, entry: AccountEntry, onRemoved: () => void = () => {}) {
    this.#adapter = adapter;
    this.#onRemoved = onRemoved;
    this.id = entry.account.id;
    const ports = adapter.forAccount(this.id);
    this.folders = new WatchedFoldersController(ports, () => void this.problems.load());
    this.instance = new InstanceController(ports);
    this.syncStatus = new SyncStatusController(ports);
    // Retried files move from "failed" to "pending" in the folder counts.
    this.problems = new ProblemsController(ports, () => void this.folders.load());
    this.activity = new ActivityController(ports);
    this.update(entry);
  }

  /** The state for the Account's tab. */
  get status(): AccountStatusKind {
    if (this.state === "unavailable") return "unavailable";
    if (this.state === "signedOut") return "signInRequired";
    const kind = this.syncStatus.view.kind;
    return kind === "synchronized" && this.failedCount > 0 ? "problems" : kind;
  }

  /** The number of Failed Synchronizations. */
  get failedCount(): number {
    return this.problems.items.length;
  }

  /** Takes what the backend says about the Account now. */
  update({ account, state, signedIn }: AccountEntry): void {
    this.account = account;
    this.state = state;
    this.signedIn = signedIn;
    if (state === "unavailable") this.stop();
    else this.#follow();
  }

  #follow(): void {
    if (this.#unfollow) return;
    const stops = [this.syncStatus.watch(), this.problems.watch()];
    this.#unfollow = () => stops.forEach((stop) => stop());
    void this.syncStatus.load();
    void this.problems.load();
  }

  /** Stops following the Account. */
  stop(): void {
    this.#unfollow?.();
    this.#unfollow = null;
  }

  /**
   * Sign out was pressed. A Paperless-ngx Account asks first, since the app cannot revoke its
   * API Token; a Paperless-AI Account signs out at once.
   */
  async requestSignOut(): Promise<void> {
    if (this.account.kind === "paperlessNgx") this.confirmingSignOut = true;
    else await this.signOut();
  }

  /** The user confirmed signing out of Paperless-ngx. */
  async confirmSignOut(): Promise<void> {
    if (!this.confirmingSignOut) return;
    this.confirmingSignOut = false;
    await this.signOut();
  }

  cancelSignOut(): void {
    this.confirmingSignOut = false;
  }

  /** Signs the Account out; its Watched Folders and history stay. `signOutFailed` says when not. */
  async signOut(): Promise<void> {
    if (this.signingOut) return;
    this.signingOut = true;
    this.clearFailures();
    try {
      await this.#adapter.signOut(this.id);
      this.signedIn = false;
      if (this.state === "signedIn") this.state = "signedOut";
    } catch {
      this.signOutFailed = true;
    } finally {
      this.signingOut = false;
    }
  }

  async loadProxyHeaderNames(): Promise<void> {
    try {
      this.proxyHeaderNames = await this.#adapter.listProxyHeaderNames(this.id);
    } catch {
      this.proxyHeaderNames = [];
    }
  }

  /** Changes the Account Name; an empty one becomes the display name. Rejects when it is not saved. */
  async rename(name: string): Promise<void> {
    this.account = await this.#adapter.renameAccount(this.id, name);
  }

  /** What failed before is out of date. */
  clearFailures(): void {
    this.signOutFailed = false;
    this.removeFailed = false;
  }

  /** "Remove account" was pressed: asks first. */
  askRemove(): void {
    this.confirmingRemoval = true;
  }

  cancelRemove(): void {
    if (!this.removing) this.confirmingRemoval = false;
  }

  /** The user confirmed the Account Removal. `removeFailed` says when it did not work. */
  async confirmRemove(): Promise<void> {
    if (!this.confirmingRemoval || this.removing) return;
    this.removing = true;
    this.clearFailures();
    try {
      await this.#adapter.removeAccount(this.id);
      this.#onRemoved();
    } catch {
      this.removeFailed = true;
    } finally {
      this.removing = false;
      this.confirmingRemoval = false;
    }
  }
}
