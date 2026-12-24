import type { Account, AccountPort, AccountPorts, SharedFolder, WatchedFolder } from "../tauri/desktop-adapter";
import type { AccountSession } from "./account-session.svelte";

/** The desktop adapter ports AccountSetup uses. */
export type AccountSetupPorts = Pick<AccountPort, "renameAccount"> & {
  forAccount(accountId: number): AccountPorts;
};

/** Another Account whose Watched Folders can be copied. */
export interface CopySource {
  account: Account;
  folders: WatchedFolder[];
}

export type AccountSetupStep = "name" | "folders";

/**
 * The steps after a new Account signed in: its Account Name, then, if other Accounts have Watched
 * Folders, copying the list of one of them. Both can be skipped, and leaving the app in between does
 * no harm: the Account is there and has no Watched Folders, so nothing is synchronized yet.
 */
export class AccountSetup {
  step = $state<AccountSetupStep>("name");
  name = $state("");
  sources = $state.raw<CopySource[]>([]);
  /** The Account to copy from; nothing is preselected. */
  sourceId = $state<number | null>(null);
  /** Folders to copy that another Account of the same Instance watches, too: the question is open. */
  shared = $state.raw<SharedFolder[]>([]);
  busy = $state(false);
  /** The current step did not work; the user can try it again or go on without it. */
  failed = $state(false);

  readonly session: AccountSession;
  readonly #adapter: AccountSetupPorts;
  readonly #onDone: () => void;
  readonly #sourcesRead: Promise<void>;

  /** `others` are the other Accounts, in the order they were added. */
  constructor(adapter: AccountSetupPorts, session: AccountSession, others: AccountSession[], onDone: () => void) {
    this.#adapter = adapter;
    this.session = session;
    this.name = session.account.name;
    this.#onDone = onDone;
    this.#sourcesRead = this.#readSources(others);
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
  }

  /** Stores the Account Name and goes on; an empty one becomes the display name. */
  async saveName(): Promise<void> {
    await this.#run(async () => {
      this.session.account = await this.#adapter.renameAccount(this.session.id, this.name);
      await this.#leaveName();
    });
  }

  /** Goes on with the Account Name as it is, so a name that cannot be saved keeps nobody here. */
  async skipName(): Promise<void> {
    await this.#run(() => this.#leaveName());
  }

  async #leaveName(): Promise<void> {
    this.name = this.session.account.name;
    await this.#sourcesRead;
    if (this.sources.length === 0) this.#onDone();
    else this.step = "folders";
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
