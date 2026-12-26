import type { Account, AccountPorts, SharedFolder, WatchedFolder } from "../tauri/desktop-adapter";
import type { AccountSession } from "./account-session.svelte";

/** The desktop adapter ports AccountSetup uses. */
export interface AccountSetupPorts {
  forAccount(accountId: number): AccountPorts;
}

/** Another Account whose Watched Folders can be copied. */
export interface CopySource {
  account: Account;
  folders: WatchedFolder[];
}

/**
 * The step after a new Account signed in: if other Accounts have Watched Folders, copying the list
 * of one of them. It can be skipped, and leaving the app meanwhile does no harm: the Account is there
 * and has no Watched Folders, so nothing is synchronized yet.
 */
export class AccountSetup {
  /** The other Accounts were read, and there is something to copy. */
  ready = $state(false);
  sources = $state.raw<CopySource[]>([]);
  /** The Account to copy from; nothing is preselected. */
  sourceId = $state<number | null>(null);
  /** Folders to copy that another Account of the same Instance watches, too: the question is open. */
  shared = $state.raw<SharedFolder[]>([]);
  busy = $state(false);
  /** Copying did not work; the user can try it again or go on without it. */
  failed = $state(false);

  readonly session: AccountSession;
  readonly #adapter: AccountSetupPorts;
  readonly #onDone: () => void;

  /** `others` are the other Accounts, in the order they were added. */
  constructor(adapter: AccountSetupPorts, session: AccountSession, others: AccountSession[], onDone: () => void) {
    this.#adapter = adapter;
    this.session = session;
    this.#onDone = onDone;
    void this.#readSources(others);
  }

  /** Also an Account that is signed out has a list; one that cannot be read is not offered. */
  async #readSources(others: AccountSession[]): Promise<void> {
    const read = others
      .filter((other) => other.state !== "unavailable")
      .map(async ({ id, account }): Promise<CopySource> => {
        const folders = await this.#adapter.forAccount(id).listWatchedFolders().catch(() => []);
        return { account, folders };
      });
    this.sources = (await Promise.all(read)).filter(({ folders }) => folders.length > 0);
    if (this.sources.length === 0) this.#onDone();
    else this.ready = true;
  }

  /**
   * Copies the Watched Folders of the selected Account. When another Account of the same Instance
   * watches their files already, `shared` asks first.
   */
  async copyFolders(): Promise<void> {
    const sourceId = this.sourceId;
    if (sourceId === null) return;
    let shared: SharedFolder[] = [];
    await this.#run(async () => {
      shared = await this.#adapter.forAccount(this.session.id).findSharedFoldersToCopy(sourceId);
      if (shared.length === 0) await this.#copy(sourceId);
    });
    // Only now that nothing runs: a busy dialog cannot take the focus.
    if (shared.length > 0) this.shared = shared;
  }

  /** The user wants the folders although another Account watches them, too. */
  async confirmShared(): Promise<void> {
    const sourceId = this.sourceId;
    if (sourceId === null || this.shared.length === 0) return;
    await this.#run(async () => {
      try {
        await this.#copy(sourceId);
      } finally {
        this.shared = [];
      }
    });
  }

  /** Back to the choice; nothing was copied. */
  cancelShared(): void {
    if (!this.busy) this.shared = [];
  }

  async #copy(sourceId: number): Promise<void> {
    await this.#adapter.forAccount(this.session.id).copyWatchedFoldersFrom(sourceId);
    this.#onDone();
  }

  /** Goes on without copying. */
  skip(): void {
    if (!this.busy) this.#onDone();
  }

  async #run(step: () => Promise<void>): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    this.failed = false;
    try {
      await step();
    } catch {
      this.failed = true;
    } finally {
      this.busy = false;
    }
  }
}
