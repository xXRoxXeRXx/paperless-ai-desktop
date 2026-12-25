import type {
  Account,
  AccountPorts,
  ActivityEntry,
  AddFolderOutcome,
  ArchiveMode,
  ExclusionOutcome,
  ExclusionRefusal,
  FailedSynchronization,
  InstanceInfo,
  InvalidTag,
  InstanceKind,
  RevealOutcome,
  SendRefusal,
  SendReport,
  SharedFolder,
  StateCounts,
  SyncProgress,
  SyncStatus,
  TagOutcome,
  WatchedFolder,
} from "./desktop-adapter";

/** What the fake keeps for one Account, as the Rust side does in that Account's database. */
export interface FakeAccountState {
  /** `null` only for the ports of a fake no Account has signed in to yet. */
  account: Account | null;
  /** The keyring holds its credentials. */
  signedIn: boolean;
  /** The kind of its Instance, as the Rust side stores it after sign-in. */
  instanceKind: InstanceKind | null;
  /**
   * The archive mode of its Instance, as the Rust side stores it after sign-in. Signing in to a
   * Paperless-AI Instance sets it to `builtin`.
   */
  archiveMode: ArchiveMode | null;
  /** The version of its Instance; signing in sets it from `demoCheck`. */
  instanceVersion: string | null;
  /** Paperless-ngx: "Tika is enabled in Paperless-ngx". */
  tikaEnabled: boolean;
  /** How often every Watched Folder was scanned again (after the Tika setting changed). */
  rescans: number;
  /** Synchronization is paused. */
  syncPaused: boolean;
  /** The overall state; pausing and resuming change it, `setSyncStatus` too. */
  syncStatus: SyncStatus;
  watchedFolders: WatchedFolder[];
  failedSynchronizations: FailedSynchronization[];
  /** The Activity log, newest first. */
  activity: ActivityEntry[];
  /** Document ids "Open in Paperless-AI" was used for. */
  openedDocuments: number[];
  /** Ids "Show in folder" was used for; ids listed in `missingFiles` answer `notFound`. */
  revealed: number[];
  missingFiles: number[];
}

/** What an Account of the fake takes from the whole app. */
export interface FakeAccountHost {
  delay(): Promise<void>;
  /** What the folder picker returns. */
  pickedFolder(): string | null;
  /** Why the file manager cannot be opened; `null` when it can. */
  fileManagerFailure(): string | null;
  /** The Watched Folders of another Account; fails when there is no usable one. */
  watchedFoldersOf(accountId: number): Promise<WatchedFolder[]>;
  /** The other usable Accounts on the Instance of `account`. */
  othersOnInstanceOf(account: Account): FakeAccountState[];
  /** Runs a method, unless a test makes it fail or wait. */
  call(name: keyof AccountPorts, method: (...args: unknown[]) => Promise<unknown>, args: unknown[]): Promise<unknown>;
}

/**
 * Every method of an Account's ports: whether it works on the Account's database, so that it fails
 * without one. A method added to the interface fails to compile here until it is listed.
 */
export const ACCOUNT_METHODS: Record<keyof AccountPorts, { needsDatabase: boolean }> = {
  pickFolder: { needsDatabase: false },
  onWatchedFoldersChanged: { needsDatabase: false },
  onSyncStatusChanged: { needsDatabase: false },
  onSyncProgress: { needsDatabase: false },
  listWatchedFolders: { needsDatabase: true },
  addWatchedFolder: { needsDatabase: true },
  findSharedFolders: { needsDatabase: true },
  findSharedFoldersToCopy: { needsDatabase: true },
  copyWatchedFoldersFrom: { needsDatabase: true },
  removeWatchedFolder: { needsDatabase: true },
  setExclusionPatterns: { needsDatabase: true },
  setFolderTag: { needsDatabase: true },
  getSyncPaused: { needsDatabase: true },
  pauseSync: { needsDatabase: true },
  resumeSync: { needsDatabase: true },
  getSyncStatus: { needsDatabase: true },
  getInstanceInfo: { needsDatabase: true },
  setTikaEnabled: { needsDatabase: true },
  listFailedSynchronizations: { needsDatabase: true },
  retryFailedSynchronizations: { needsDatabase: true },
  revealLocalFile: { needsDatabase: true },
  forgetSentFile: { needsDatabase: true },
  sendFiles: { needsDatabase: true },
  listActivity: { needsDatabase: true },
  openDocument: { needsDatabase: true },
};

/**
 * One Account of the fake, with its own state and its own events: what `forAccount` answers. The
 * test and demo hooks play what the backend does on its own for this Account.
 */
export class FakeAccount implements AccountPorts {
  /** The fake's internals: the browser demo uses them; tests should not. */
  readonly state: FakeAccountState;
  readonly #host: FakeAccountHost;

  /** `unusable` is the id of an Account that does not exist or whose database cannot be opened. */
  constructor(host: FakeAccountHost, initial: Partial<FakeAccountState> = {}, unusable: number | null = null) {
    this.#host = host;
    // Demo data is shared; the fake changes only its own copy.
    this.state = structuredClone({
      account: null,
      signedIn: false,
      instanceKind: null,
      archiveMode: null,
      instanceVersion: null,
      tikaEnabled: false,
      rescans: 0,
      syncPaused: false,
      syncStatus: "synchronized",
      watchedFolders: [],
      failedSynchronizations: [],
      activity: [],
      openedDocuments: [],
      revealed: [],
      missingFiles: [],
      ...initial,
    });
    for (const name of Object.keys(ACCOUNT_METHODS) as (keyof AccountPorts)[]) {
      const method = (this[name] as (...args: unknown[]) => Promise<unknown>).bind(this);
      const refused = unusable !== null && ACCOUNT_METHODS[name].needsDatabase;
      Object.defineProperty(this, name, {
        configurable: true,
        writable: true,
        value: (...args: unknown[]) =>
          // As the Rust commands: never a fallback to another Account.
          refused ? Promise.reject(`there is no usable Account ${unusable}`) : host.call(name, method, args),
      });
    }
  }

  /** Test and demo hook: Synchronization wrote `entry` to the Activity log (newest first). */
  recordActivity(entry: ActivityEntry): void {
    this.state.activity = [structuredClone(entry), ...this.state.activity.filter((item) => item.id !== entry.id)];
  }

  /** Test and demo hook: Synchronization recorded these Failed Synchronizations. */
  recordFailedSynchronizations(items: FailedSynchronization[]): void {
    const ids = new Set(items.map((item) => item.id));
    this.state.failedSynchronizations = [
      ...this.state.failedSynchronizations.filter((item) => !ids.has(item.id)),
      ...structuredClone(items),
    ];
  }

  /** Test and demo hook: Synchronization moved the counts of a Watched Folder on. */
  setFolderCounts(id: number, counts: StateCounts): void {
    const folder = this.state.watchedFolders.find((candidate) => candidate.id === id);
    if (folder) folder.counts = { ...counts };
  }

  /**
   * Test and demo hook: Synchronization stored newer facts about the signed-in Instance (its
   * version after an upgrade, or its archive mode), as the queue runner does while the app runs.
   */
  storeInstanceInfo(info: Partial<Pick<InstanceInfo, "version" | "archiveMode">>): void {
    if (info.version !== undefined) this.state.instanceVersion = info.version;
    if (info.archiveMode !== undefined) this.state.archiveMode = info.archiveMode;
  }

  async pickFolder(_title: string): Promise<string | null> {
    return this.#host.pickedFolder();
  }

  async listWatchedFolders(): Promise<WatchedFolder[]> {
    await this.#host.delay();
    return structuredClone(this.state.watchedFolders);
  }

  /** Refuses overlaps like the Rust `watched_folders::check_overlap` (paths compared lexically). */
  async addWatchedFolder(input: string, tag: string | null = null): Promise<AddFolderOutcome> {
    await this.#host.delay();
    const normalised = normaliseTag(tag);
    if (typeof normalised === "object" && normalised) return { kind: "refused", refusal: normalised };
    const path = trimFolderPath(input);
    for (const existing of this.state.watchedFolders) {
      const relation = folderRelation(path, existing.path);
      if (relation === "same") return { kind: "refused", refusal: { kind: "alreadyWatched", path } };
      if (relation === "inside") {
        return { kind: "refused", refusal: { kind: "insideWatchedFolder", path, existingPath: existing.path } };
      }
      if (relation === "contains") {
        return { kind: "refused", refusal: { kind: "containsWatchedFolder", path, existingPath: existing.path } };
      }
    }
    const id = Math.max(0, ...this.state.watchedFolders.map((folder) => folder.id)) + 1;
    const folder: WatchedFolder = {
      id,
      path,
      exclusionPatterns: [],
      tag: normalised,
      tagRefused: false,
      counts: { pending: 0, synchronized: 0, duplicate: 0, failed: 0 },
      available: true,
    };
    this.state.watchedFolders.push(folder);
    return { kind: "added", folder: structuredClone(folder) };
  }

  async findSharedFolders(path: string): Promise<SharedFolder[]> {
    await this.#host.delay();
    return this.#sharedWithOthers([trimFolderPath(path)]);
  }

  async findSharedFoldersToCopy(sourceAccountId: number): Promise<SharedFolder[]> {
    const source = await this.#host.watchedFoldersOf(sourceAccountId);
    return this.#sharedWithOthers(source.map((folder) => folder.path));
  }

  /** Like the Rust `Accounts::shared_with_others`: what overlaps within the Account is not added. */
  #sharedWithOthers(paths: string[]): SharedFolder[] {
    const { account, watchedFolders } = this.state;
    if (!account) return [];
    const candidates = paths.filter((path) => watchedFolders.every((own) => !folderRelation(path, own.path)));
    return this.#host.othersOnInstanceOf(account).flatMap((other) =>
      other.watchedFolders.flatMap((existing) =>
        candidates
          .filter((path) => folderRelation(path, existing.path))
          .map((path) => ({ path, accountName: other.account!.name, existingPath: existing.path })),
      ),
    );
  }

  /** Like the backend: leaves out what overlaps, so copying twice changes nothing. */
  async copyWatchedFoldersFrom(sourceAccountId: number): Promise<void> {
    const source = await this.#host.watchedFoldersOf(sourceAccountId);
    for (const { path, exclusionPatterns, tag } of source) {
      const outcome = await this.addWatchedFolder(path, tag);
      if (outcome.kind === "added") await this.setExclusionPatterns(outcome.folder.id, exclusionPatterns);
    }
  }

  async removeWatchedFolder(id: number): Promise<void> {
    await this.#host.delay();
    this.state.watchedFolders = this.state.watchedFolders.filter((folder) => folder.id !== id);
    // Like the backend: the folder's Local Files go, so do their Failed Synchronizations.
    // Activity stays; it names files by path and outlives the folder.
    this.state.failedSynchronizations = this.state.failedSynchronizations.filter(
      (item) => item.watchedFolderId !== id,
    );
  }

  readonly #folderListeners = new Set<() => void>();

  async onWatchedFoldersChanged(handler: () => void): Promise<() => void> {
    this.#folderListeners.add(handler);
    return () => this.#folderListeners.delete(handler);
  }

  /** Test and demo hook: a Watched Folder became available or not, like the backend reports it. */
  setFolderAvailable(id: number, available: boolean): void {
    const folder = this.state.watchedFolders.find((candidate) => candidate.id === id);
    if (!folder || folder.available === available) return;
    folder.available = available;
    this.#foldersChanged();
  }

  /** Test and demo hook: a scan forgot the Local Files behind these Failed Synchronizations. */
  forgetFailedSynchronizations(ids: number[]): void {
    this.state.failedSynchronizations = this.state.failedSynchronizations.filter((item) => !ids.includes(item.id));
    this.#foldersChanged();
  }

  #foldersChanged(): void {
    for (const listener of this.#folderListeners) listener();
  }

  /** Normalises and refuses like the Rust `exclusions::normalize_patterns` (simplified). */
  async setExclusionPatterns(folderId: number, patterns: string[]): Promise<ExclusionOutcome> {
    await this.#host.delay();
    const folder = this.state.watchedFolders.find((candidate) => candidate.id === folderId);
    if (!folder) return { kind: "refused", refusal: { kind: "folderNotFound" } };
    const normalised: string[] = [];
    for (const raw of patterns) {
      const pattern = raw.trim().replaceAll("\\", "/").replace(/^(\.\/)+/, "").replace(/\/+$/, "");
      if (pattern === "") continue;
      const refusal = patternRefusal(pattern);
      if (refusal) return { kind: "refused", refusal };
      if (!normalised.some((existing) => existing.toLowerCase() === pattern.toLowerCase())) normalised.push(pattern);
    }
    folder.exclusionPatterns = normalised;
    return { kind: "saved", patterns: [...normalised] };
  }

  async setFolderTag(folderId: number, tag: string | null): Promise<TagOutcome> {
    await this.#host.delay();
    const normalised = normaliseTag(tag);
    if (typeof normalised === "object" && normalised) return { kind: "refused", refusal: normalised };
    const folder = this.state.watchedFolders.find((candidate) => candidate.id === folderId);
    if (!folder) return { kind: "refused", refusal: { kind: "folderNotFound" } };
    folder.tag = normalised;
    folder.tagRefused = false;
    return { kind: "saved", tag: normalised };
  }

  /** Test and demo hook: an upload from the folder went without its tag. */
  refuseFolderTag(id: number): void {
    const folder = this.state.watchedFolders.find((candidate) => candidate.id === id);
    if (folder) folder.tagRefused = true;
  }

  async getSyncPaused(): Promise<boolean> {
    return this.state.syncPaused;
  }

  async pauseSync(): Promise<void> {
    this.state.syncPaused = true;
    if (!this.#needsSignIn()) this.setSyncStatus("paused");
  }

  async resumeSync(): Promise<void> {
    this.state.syncPaused = false;
    if (!this.#needsSignIn()) this.setSyncStatus("synchronized");
  }

  /** Like the backend: pausing and resuming do not hide that the user has to sign in. */
  #needsSignIn(): boolean {
    return this.state.syncStatus === "signInRequired" || this.state.syncStatus === "companionMode";
  }

  async getSyncStatus(): Promise<SyncStatus> {
    return this.state.syncStatus;
  }

  readonly #statusListeners = new Set<(status: SyncStatus) => void>();

  async onSyncStatusChanged(handler: (status: SyncStatus) => void): Promise<() => void> {
    this.#statusListeners.add(handler);
    return () => this.#statusListeners.delete(handler);
  }

  readonly #progressListeners = new Set<(progress: SyncProgress) => void>();

  async onSyncProgress(handler: (progress: SyncProgress) => void): Promise<() => void> {
    this.#progressListeners.add(handler);
    return () => this.#progressListeners.delete(handler);
  }

  /** Test and demo hook: the backend reports progress of the running Synchronization. */
  emitSyncProgress(progress: SyncProgress): void {
    for (const listener of this.#progressListeners) listener(progress);
  }

  async getInstanceInfo(): Promise<InstanceInfo> {
    await this.#host.delay();
    return {
      kind: this.state.instanceKind,
      archiveMode: this.state.archiveMode,
      version: this.state.instanceVersion,
      tikaEnabled: this.state.tikaEnabled,
    };
  }

  async setTikaEnabled(enabled: boolean): Promise<void> {
    await this.#host.delay();
    this.state.tikaEnabled = enabled;
    this.state.rescans += 1;
  }

  async listFailedSynchronizations(): Promise<FailedSynchronization[]> {
    await this.#host.delay();
    return structuredClone(this.state.failedSynchronizations);
  }

  /** Like the backend: the rows go back to pending (the folder counts move along). */
  async retryFailedSynchronizations(ids?: number[]): Promise<number> {
    await this.#host.delay();
    const retried = this.state.failedSynchronizations.filter((item) => !ids || ids.includes(item.id));
    this.state.failedSynchronizations = this.state.failedSynchronizations.filter((item) => !retried.includes(item));
    for (const item of retried) {
      const folder = this.state.watchedFolders.find((candidate) => candidate.id === item.watchedFolderId);
      if (folder && folder.counts.failed > 0) {
        folder.counts.failed -= 1;
        folder.counts.pending += 1;
      }
    }
    return retried.length;
  }

  async revealLocalFile(id: number): Promise<RevealOutcome> {
    if (this.state.missingFiles.includes(id)) return { kind: "notFound" };
    const failure = this.#host.fileManagerFailure();
    if (failure !== null) return { kind: "failed", message: failure };
    this.state.revealed.push(id);
    return { kind: "shown" };
  }

  async forgetSentFile(id: number): Promise<void> {
    await this.#host.delay();
    this.state.failedSynchronizations = this.state.failedSynchronizations.filter(
      (item) => item.id !== id || item.watchedFolderId !== null,
    );
  }

  /**
   * The fake has no disk, so the name says what a file is: a folder has no extension, and `missing`
   * in the name plays a file that is gone. Files in a Watched Folder count as synchronized. Unless
   * Synchronization is held up, each sent file shows up in Activity as uploaded.
   */
  async sendFiles(paths: string[]): Promise<SendReport> {
    await this.#host.delay();
    const report: SendReport = { queued: 0, alreadySynchronized: 0, refused: [] };
    for (const path of new Set(paths)) {
      const reason = sendRefusal(path);
      if (reason) report.refused.push({ path, reason });
      else if (this.state.watchedFolders.some((folder) => folderRelation(path, folder.path) === "inside")) {
        report.alreadySynchronized += 1;
      } else {
        report.queued += 1;
        if (this.state.syncStatus === "synchronized" || this.state.syncStatus === "synchronizing") this.#uploaded(path);
      }
    }
    return report;
  }

  #uploaded(path: string): void {
    const cut = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
    const next = (values: (number | null)[]) => Math.max(0, ...values.map((value) => value ?? 0)) + 1;
    this.recordActivity({
      id: next(this.state.activity.map((entry) => entry.id)),
      occurredAt: Date.now(),
      kind: "uploaded",
      folderPath: path.slice(0, cut),
      relativePath: path.slice(cut + 1),
      documentId: next(this.state.activity.map((entry) => entry.documentId)),
      reason: null,
    });
  }

  async listActivity(): Promise<ActivityEntry[]> {
    await this.#host.delay();
    return structuredClone(this.state.activity);
  }

  async openDocument(documentId: number): Promise<void> {
    this.state.openedDocuments.push(documentId);
  }

  /** Test and demo hook: the backend reports a new overall state (e.g. `offline`). */
  setSyncStatus(status: SyncStatus): void {
    if (this.state.syncStatus === status) return;
    this.state.syncStatus = status;
    for (const listener of this.#statusListeners) listener(status);
  }

  /** The credentials changed (sign-in or Sign-out), as the Rust `SyncEngine::change_credentials`. */
  credentialsChanged(signedIn: boolean): void {
    this.state.signedIn = signedIn;
    this.setSyncStatus(this.state.syncPaused ? "paused" : "synchronized");
  }
}

function sendRefusal(path: string): SendRefusal | null {
  const name = path.split(/[\\/]/).at(-1) ?? "";
  if (name.includes("missing")) return { kind: "notFound" };
  if (/^(\.|~\$)|\.(tmp|part)$/i.test(name)) return { kind: "hiddenOrTemporary" };
  if (!name.includes(".")) return { kind: "folder" };
  if (name.includes("locked")) return { kind: "unreadable", message: "Access is denied. (os error 5)" };
  return /\.(pdf|jpe?g|png|tiff?|webp|gif|bmp|txt|md|csv)$/i.test(name) ? null : { kind: "unsupportedType" };
}

function patternRefusal(pattern: string): ExclusionRefusal | null {
  if (pattern.startsWith("/") || /^[a-z]:/i.test(pattern) || pattern.split("/").includes("..")) {
    return { kind: "notRelative", pattern };
  }
  if (pattern.startsWith("!")) return { kind: "negation", pattern };
  const unbalanced = (open: string, close: string) => pattern.split(open).length !== pattern.split(close).length;
  if (unbalanced("[", "]") || unbalanced("{", "}")) {
    return { kind: "invalidGlob", pattern, message: "unclosed character class or alternation" };
  }
  return null;
}

function trimFolderPath(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  return trimmed === "" ? path.slice(0, 1) : trimmed;
}

/** Windows-style paths compare without case and with either separator, POSIX paths exactly. */
function folderParts(path: string): string[] {
  const windows = /^([a-z]:|\\\\)/i.test(path);
  const parts = path.split(windows ? /[\\/]+/ : /\/+/).filter((part) => part !== "");
  return windows ? parts.map((part) => part.toLowerCase()) : parts;
}

function folderRelation(candidate: string, existing: string): "same" | "inside" | "contains" | null {
  const a = folderParts(candidate);
  const b = folderParts(existing);
  const common = a.findIndex((part, index) => part !== b[index]);
  const shared = common === -1 ? a.length : common;
  if (shared === a.length && shared === b.length) return "same";
  if (shared === b.length) return "inside";
  if (shared === a.length) return "contains";
  return null;
}

/** Like the Rust `tag::normalize`: the tag as stored, or why it is refused. */
function normaliseTag(raw: string | null): string | null | InvalidTag {
  const tag = raw?.trim() ?? "";
  if (tag === "") return null;
  if (tag.includes(",")) return { kind: "tagHasComma" };
  return [...tag].length > 128 ? { kind: "tagTooLong", max: 128 } : tag;
}
