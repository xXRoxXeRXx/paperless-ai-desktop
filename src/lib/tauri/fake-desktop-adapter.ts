import { DEFAULT_PREFERENCES } from "../settings/preferences";
import type {
  Account,
  AccountPorts,
  AccountStatus,
  ActivityEntry,
  AddFolderOutcome,
  ArchiveMode,
  ApiKeySignIn,
  ApiTokenSignIn,
  CodeSignIn,
  DesktopAdapter,
  ExclusionOutcome,
  ExclusionRefusal,
  FailedSynchronization,
  InstanceKind,
  InstanceCheck,
  InstanceInfo,
  AvailableUpdate,
  UpdateDownloadEvent,
  PasswordSignIn,
  Preferences,
  RevealOutcome,
  SignInOutcome,
  StateCounts,
  SyncProgress,
  SyncStatus,
  WatchedFolder,
} from "./desktop-adapter";

/** A user of the fake Instance. */
export interface FakeUser {
  id: number;
  username: string;
  password: string;
  displayName: string | null;
  /** Set for Accounts with two-factor authentication. */
  twoFactorCode?: string;
}

/** The password every demo user signs in with, as in the Rust `FakeInstance`. */
export const FAKE_PASSWORD = "correct horse";

/**
 * Demo users: `anna` signs in with the password alone; `bob` has no display name and needs the
 * two-factor code `123456`. In the code step, `000000` lets the ticket expire.
 */
export const DEMO_USERS: FakeUser[] = [
  { id: 1, username: "anna", password: FAKE_PASSWORD, displayName: "Anna" },
  { id: 2, username: "bob", password: FAKE_PASSWORD, displayName: null, twoFactorCode: "123456" },
];

/** In the code step, this code makes the fake answer `ticketExpired`. */
export const EXPIRING_CODE = "000000";

/** Personal API Keys of the demo users: key -> user id. */
export const DEMO_API_KEYS: Record<string, number> = { pai_demo_anna: 1, pai_demo_bob: 2 };

/**
 * API Tokens of the demo Paperless-ngx users: token -> user. Valid on every demo Paperless-ngx
 * address (see `demoNgxServer`).
 */
export const DEMO_API_TOKENS: Record<string, { id: number; displayName: string }> = {
  ngx_demo_anna: { id: 3, displayName: "Anna Muster" },
  ngx_demo_bob: { id: 4, displayName: "bob" },
};

/** A key the fake treats as the global legacy key: valid, but it belongs to no user. */
export const LEGACY_API_KEY = "legacy-demo-key";

/** The Instance's answer when password sign-in is switched off (routes/appToken.ts). */
export const PASSWORD_LOGIN_DISABLED_MESSAGE =
  "Signing in with a password is switched off – create an API key in Paperless-AI (Settings → API keys) and enter it in the app";

/** The folder the fake folder picker always returns. */
export const DEMO_PICKED_FOLDER = "/home/anna/Scans";

/** The Watched Folder the browser demo (`npm run dev`) starts with. */
export const DEMO_WATCHED_FOLDERS: WatchedFolder[] = [
  {
    id: 1,
    path: "/home/anna/Documents/Paperless",
    exclusionPatterns: ["**/tmp/**"],
    counts: { synchronized: 128, duplicate: 4, failed: 2, pending: 7 },
    available: true,
  },
  {
    id: 2,
    path: "/media/anna/USB-STICK/Scans",
    exclusionPatterns: [],
    counts: { synchronized: 31, duplicate: 0, failed: 0, pending: 0 },
    available: false,
  },
];

/** Failed Synchronizations of the demo: the two `failed` files of the first demo folder. */
export const DEMO_FAILED_SYNCHRONIZATIONS: FailedSynchronization[] = [
  {
    id: 101,
    watchedFolderId: 1,
    folderPath: "/home/anna/Documents/Paperless",
    relativePath: "Verträge/Mietvertrag-2026.docx",
    fileName: "Mietvertrag-2026.docx",
    // The Instance's own message.
    reason: { code: null, detail: "The file is password-protected and cannot be read." },
    failedAt: Date.UTC(2026, 11, 4, 9, 12),
  },
  {
    id: 102,
    watchedFolderId: 1,
    folderPath: "/home/anna/Documents/Paperless",
    relativePath: "Scans/2026-11-28_scan_0042.pdf",
    fileName: "2026-11-28_scan_0042.pdf",
    // A reason the app gives itself, translated.
    reason: { code: "noOutcome", detail: null },
    failedAt: Date.UTC(2026, 11, 3, 17, 40),
  },
];

const DEMO_FOLDER = "/home/anna/Documents/Paperless";

/** Activity of the demo, newest first: every kind. */
export const DEMO_ACTIVITY: ActivityEntry[] = [
  {
    id: 6,
    occurredAt: Date.UTC(2026, 11, 4, 9, 14),
    kind: "uploaded",
    folderPath: DEMO_FOLDER,
    relativePath: "Rechnungen/2026-12-04_Stadtwerke.pdf",
    documentId: 1287,
    reason: null,
  },
  {
    id: 5,
    occurredAt: Date.UTC(2026, 11, 4, 9, 12),
    kind: "failed",
    folderPath: DEMO_FOLDER,
    relativePath: "Verträge/Mietvertrag-2026.docx",
    documentId: null,
    reason: { code: null, detail: "The file is password-protected and cannot be read." },
  },
  {
    id: 4,
    occurredAt: Date.UTC(2026, 11, 4, 8, 55),
    kind: "versionUploaded",
    folderPath: DEMO_FOLDER,
    relativePath: "Verträge/Kaufvertrag-Auto.pdf",
    documentId: 1102,
    reason: null,
  },
  {
    id: 3,
    occurredAt: Date.UTC(2026, 11, 3, 18, 2),
    kind: "duplicate",
    folderPath: DEMO_FOLDER,
    relativePath: "Scans/2026-11-28_scan_0041.pdf",
    documentId: 1250,
    // Shown only for a Paperless-ngx Account: only Paperless-ngx 3.x keeps a Duplicate Copy.
    duplicateCopyDocumentId: 1251,
    reason: null,
  },
  {
    id: 2,
    occurredAt: Date.UTC(2026, 11, 3, 17, 40),
    kind: "uploaded",
    folderPath: "/media/anna/USB-STICK/Scans",
    relativePath: "Kontoauszug-November.pdf",
    documentId: 1248,
    reason: null,
  },
  {
    id: 1,
    occurredAt: Date.UTC(2026, 11, 3, 17, 38),
    kind: "uploaded",
    folderPath: DEMO_FOLDER,
    relativePath: "Rechnungen/2026-11-30_Telekom.pdf",
    documentId: 1249,
    reason: null,
  },
];

/**
 * Every method of the adapter and of an Account's ports, so the fake can make any of them fail or wait. A method added to
 * the interface fails to compile here until it is listed.
 */
const ADAPTER_METHODS: Record<AdapterMethod, true> = {
  getAppVersion: true,
  checkInstance: true,
  getDefaultDeviceName: true,
  getAccount: true,
  signIn: true,
  signInWithCode: true,
  signInWithApiKey: true,
  signInWithApiToken: true,
  signOut: true,
  onAccountChanged: true,
  pickFolder: true,
  listWatchedFolders: true,
  addWatchedFolder: true,
  removeWatchedFolder: true,
  onWatchedFoldersChanged: true,
  setExclusionPatterns: true,
  getSyncPaused: true,
  pauseSync: true,
  resumeSync: true,
  getSyncStatus: true,
  onSyncStatusChanged: true,
  onSyncProgress: true,
  getInstanceInfo: true,
  setTikaEnabled: true,
  openRepository: true,
  openLogFolder: true,
  checkForUpdate: true,
  prepareUpdate: true,
  installUpdate: true,
  abandonUpdate: true,
  relaunch: true,
  listFailedSynchronizations: true,
  retryFailedSynchronizations: true,
  revealLocalFile: true,
  listActivity: true,
  openDocument: true,
  getPreferences: true,
  setPreferences: true,
};

export type AdapterMethod = Exclude<keyof DesktopAdapter, "forAccount"> | keyof AccountPorts;

/** State the fake starts from; tests override what they need. */
export interface FakeDesktopState {
  appVersion: string;
  deviceName: string;
  /** The Account "in the keyring". */
  account: Account | null;
  users: FakeUser[];
  /** Valid personal API Keys: key -> user id. */
  apiKeys: Record<string, number>;
  /** Valid Paperless-ngx API Tokens: token -> user. */
  apiTokens: Record<string, { id: number; displayName: string }>;
  /** The kind of the signed-in Instance, as the Rust side stores it after sign-in. */
  instanceKind: InstanceKind | null;
  /**
   * Whether the Instance refuses password sign-in. In the browser, an address whose host contains
   * `sso` behaves like this as well.
   */
  passwordLoginDisabled: boolean;
  /** Fixed answers of `checkInstance`, by normalised address. Other addresses follow `demoCheck`. */
  instances: Record<string, InstanceCheck>;
  /**
   * The archive mode of the signed-in Instance, as the Rust side stores it after sign-in. Signing
   * in to a Paperless-AI Instance sets it to `builtin`.
   */
  archiveMode: ArchiveMode | null;
  /** The Paperless-AI version of the signed-in Instance; signing in sets it from `demoCheck`. */
  instanceVersion: string | null;
  /** Paperless-ngx: "Tika is enabled in Paperless-ngx". */
  tikaEnabled: boolean;
  /** How often every Watched Folder was scanned again (after the Tika setting changed). */
  rescans: number;
  /** How often "Repository" in Settings → About was opened. */
  repositoryOpened: number;
  /** How often "Open log folder" was used. */
  logFolderOpened: number;
  /** Synchronization is paused. */
  syncPaused: boolean;
  failedSynchronizations: FailedSynchronization[];
  /** The Activity log, newest first. */
  activity: ActivityEntry[];
  /** Document ids "Open in Paperless-AI" was used for. */
  openedDocuments: number[];
  /** Stored settings, as in the app database. */
  preferences: Preferences;
  /** The system refuses to change the login item ("Start with the system"). */
  loginItemRefused: boolean;
  /** What the next update check finds; `null` = this version is the latest. */
  availableUpdate: AvailableUpdate | null;
  /** Number of update checks, for tests. */
  updateChecks: number;
  /** Failures to play: the check, the pause before installing, or the install. */
  updateCheckFails: boolean;
  prepareUpdateFails: boolean;
  updateInstallFails: boolean;
  /** What happened around an install, in order: `prepared`, `installed`, `abandoned`, `relaunched`. */
  updateSteps: string[];
  /** Ids "Show in folder" was used for; ids listed in `missingFiles` answer `notFound`. */
  revealed: number[];
  missingFiles: number[];
  /** "Show in folder" cannot open the file manager: it answers `failed` with this message. */
  fileManagerFailure: string | null;
  /** The overall state; pausing and resuming change it, `setSyncStatus` too. */
  syncStatus: SyncStatus;
  watchedFolders: WatchedFolder[];
  /** What the folder picker returns; `null` acts as if the user cancelled. */
  pickedFolder: string | null;
  /** Simulated time a backend call takes, so `npm run dev` shows loading states. */
  latencyMs: number;
}

/**
 * An in-memory backend for `npm run dev` in a browser and for tests.
 *
 * Tests talk to it as the app does, through the `DesktopAdapter` methods, and do not read or
 * write `state`:
 * - set up with the constructor's options, or with adapter calls (`setPreferences`, a sign-in);
 * - check what happened with adapter calls (`getPreferences`, `getAccount`, …), or with
 *   `vi.spyOn` for commands that answer nothing (`openLogFolder`);
 * - play a backend that fails with `failNext` / `failAlways`, or that answers late with
 *   `holdNext` / `holdAll`;
 * - play what the backend or the user does on their own with the test hooks: `setSyncStatus`,
 *   `emitSyncProgress`, `setFolderAvailable`, `setFolderCounts`, `storeInstanceInfo`,
 *   `recordActivity`, `recordFailedSynchronizations`, `setPickedFolder`,
 *   `setFileManagerFailure`, `expireTickets`.
 */
export class FakeDesktopAdapter implements DesktopAdapter, AccountPorts {
  /** The fake's internals: the browser demo uses them; tests should not (see above). */
  readonly state: FakeDesktopState;
  /** Methods that fail: once (`failNext`) or until the end of the test (`failAlways`). */
  readonly #failures = new Map<AdapterMethod, { error: unknown; once: boolean }>();
  /** Methods whose answers wait until the test releases them: the next one, or all. */
  readonly #holds = new Map<AdapterMethod, { released: Promise<void>; once: boolean }>();

  constructor(initial: Partial<FakeDesktopState> = {}) {
    this.state = {
      appVersion: "0.0.0-dev",
      deviceName: "Paperless-AI Desktop (fake-pc)",
      account: null,
      users: DEMO_USERS,
      apiKeys: DEMO_API_KEYS,
      apiTokens: DEMO_API_TOKENS,
      instanceKind: null,
      passwordLoginDisabled: false,
      instances: {},
      archiveMode: null,
      instanceVersion: null,
      tikaEnabled: false,
      rescans: 0,
      repositoryOpened: 0,
      logFolderOpened: 0,
      syncPaused: false,
      syncStatus: "synchronized",
      failedSynchronizations: [],
      activity: [],
      openedDocuments: [],
      preferences: { ...DEFAULT_PREFERENCES },
      loginItemRefused: false,
      availableUpdate: null,
      updateChecks: 0,
      updateCheckFails: false,
      prepareUpdateFails: false,
      updateInstallFails: false,
      updateSteps: [],
      revealed: [],
      missingFiles: [],
      fileManagerFailure: null,
      watchedFolders: [],
      pickedFolder: DEMO_PICKED_FOLDER,
      latencyMs: 0,
      ...initial,
    };
    // The demo list is shared; the fake changes only its own copy.
    this.state.watchedFolders = structuredClone(this.state.watchedFolders);
    this.state.failedSynchronizations = structuredClone(this.state.failedSynchronizations);
    this.state.activity = structuredClone(this.state.activity);
    for (const name of Object.keys(ADAPTER_METHODS) as AdapterMethod[]) {
      const method = (this[name] as (...args: unknown[]) => Promise<unknown>).bind(this);
      Object.defineProperty(this, name, {
        configurable: true,
        writable: true,
        value: (...args: unknown[]) => this.#call(name, method, args),
      });
    }
  }

  /** The next call of `method` fails with `error`, as the backend would; later calls work. */
  failNext(method: AdapterMethod, error: unknown = new Error(`${method} failed`)): void {
    this.#failures.set(method, { error, once: true });
  }

  /** Every call of `method` fails with `error`. */
  failAlways(method: AdapterMethod, error: unknown = new Error(`${method} failed`)): void {
    this.#failures.set(method, { error, once: false });
  }

  /**
   * The next call of `method` does its work at once (a read reads now) but answers only when the
   * returned function is called: a slow backend, whose answer can arrive after newer events.
   */
  holdNext(method: AdapterMethod): () => void {
    return this.#hold(method, true);
  }

  /** Like `holdNext`, for every call until the returned function is called. */
  holdAll(method: AdapterMethod): () => void {
    return this.#hold(method, false);
  }

  #hold(method: AdapterMethod, once: boolean): () => void {
    let release!: () => void;
    const released = new Promise<void>((resolve) => (release = resolve));
    this.#holds.set(method, { released, once });
    return () => {
      if (this.#holds.get(method)?.released === released) this.#holds.delete(method);
      release();
    };
  }

  #call(name: AdapterMethod, method: (...args: unknown[]) => Promise<unknown>, args: unknown[]): Promise<unknown> {
    const failure = this.#failures.get(name);
    if (failure) {
      if (failure.once) this.#failures.delete(name);
      return Promise.reject(failure.error);
    }
    const hold = this.#holds.get(name);
    if (hold) {
      if (hold.once) this.#holds.delete(name);
      const answer = method(...args);
      return hold.released.then(() => answer);
    }
    return method(...args);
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

  /** Test and demo hook: what the user picks in the next folder picker; `null` cancels. */
  setPickedFolder(path: string | null): void {
    this.state.pickedFolder = path;
  }

  /** Test and demo hook: "Show in folder" cannot open the file manager (`null`: it can again). */
  setFileManagerFailure(message: string | null): void {
    this.state.fileManagerFailure = message;
  }

  /**
   * Test and demo hook: Synchronization stored newer facts about the signed-in Instance (its
   * version after an upgrade, or its archive mode), as the queue runner does while the app runs.
   */
  storeInstanceInfo(info: Partial<Pick<InstanceInfo, "version" | "archiveMode">>): void {
    if (info.version !== undefined) this.state.instanceVersion = info.version;
    if (info.archiveMode !== undefined) this.state.archiveMode = info.archiveMode;
  }

  /** Open two-factor tickets: ticket -> user. */
  readonly #tickets = new Map<string, FakeUser>();
  #issued = 0;
  /** Device names sent with sign-in requests, for tests. */
  readonly deviceNames: string[] = [];

  async getAppVersion(): Promise<string> {
    return this.state.appVersion;
  }

  async checkInstance(input: string): Promise<InstanceCheck> {
    await this.delay();
    const url = normaliseUrl(input);
    return this.state.instances[url] ?? demoCheck(url);
  }

  async getDefaultDeviceName(): Promise<string> {
    return this.state.deviceName;
  }

  async getAccount(): Promise<AccountStatus> {
    const account = this.state.account;
    return account ? this.statusFor(account) : { kind: "signedOut" };
  }

  async signOut(_accountId?: number): Promise<void> {
    await this.delay();
    this.state.account = null;
  }

  readonly #accountListeners = new Set<() => void>();

  async onAccountChanged(handler: () => void): Promise<() => void> {
    this.#accountListeners.add(handler);
    return () => this.#accountListeners.delete(handler);
  }

  /** Test and demo hook: the keyring, locked so far, is unlocked and holds `account`. */
  unlockKeyring(account: Account): void {
    this.state.account = account;
    for (const listener of this.#accountListeners) listener();
  }

  /** The fake has one state, whichever Account is signed in, so it is every Account's ports. */
  forAccount(_accountId: number): AccountPorts {
    return this;
  }

  /** The id of each Account that signed in so far, by its identity. */
  readonly #accountIds = new Map<string, number>();

  #accountId(kind: InstanceKind, instanceUrl: string, userId: number): number {
    const identity = `${kind} ${instanceUrl} ${userId}`;
    const id = this.#accountIds.get(identity) ?? this.#accountIds.size + 1;
    this.#accountIds.set(identity, id);
    return id;
  }

  async signIn({ url, username, password, deviceName }: PasswordSignIn): Promise<SignInOutcome> {
    await this.delay();
    this.deviceNames.push(deviceName);
    if (this.state.passwordLoginDisabled || hostOf(url).includes("sso")) {
      return { kind: "failed", reason: "passwordLoginDisabled", message: PASSWORD_LOGIN_DISABLED_MESSAGE };
    }
    const user = this.state.users.find((candidate) => candidate.username === username.trim());
    if (!user || user.password !== password) {
      return { kind: "failed", reason: "wrongCredentials", message: "Invalid username or password" };
    }
    if (user.twoFactorCode) {
      const ticket = `ticket-${++this.#issued}`;
      this.#tickets.set(ticket, user);
      return { kind: "twoFactor", ticket };
    }
    return this.signedIn(url, user);
  }

  async signInWithCode({ url, ticket, code, deviceName }: CodeSignIn): Promise<SignInOutcome> {
    await this.delay();
    this.deviceNames.push(deviceName);
    const user = this.#tickets.get(ticket);
    if (!user || code.trim() === EXPIRING_CODE) {
      this.#tickets.delete(ticket);
      return { kind: "failed", reason: "ticketExpired", message: "The sign-in has expired" };
    }
    if (code.trim() !== user.twoFactorCode) {
      return { kind: "failed", reason: "wrongCode", message: "Wrong code" };
    }
    this.#tickets.delete(ticket);
    return this.signedIn(url, user);
  }

  async signInWithApiKey({ url, apiKey }: ApiKeySignIn): Promise<SignInOutcome> {
    await this.delay();
    const key = apiKey.trim();
    if (key === LEGACY_API_KEY) return { kind: "failed", reason: "notPersonalKey", message: null };
    const user = this.state.users.find((candidate) => candidate.id === this.state.apiKeys[key]);
    if (!user) return { kind: "failed", reason: "invalidKey", message: null };
    return this.signedIn(url, user);
  }

  async signInWithApiToken({ url, apiToken }: ApiTokenSignIn): Promise<SignInOutcome> {
    await this.delay();
    const instanceUrl = normaliseUrl(url);
    const host = new URL(instanceUrl).hostname;
    if (host.includes("badhost")) return { kind: "failed", reason: "hostNotAllowed", message: host };
    const server = demoNgxServer(instanceUrl);
    if (!server) return { kind: "failed", reason: "unreachable", message: null };
    const user = this.state.apiTokens[apiToken.trim()];
    // As Paperless-ngx: the token is checked before the version headers are sent.
    if (!user) return { kind: "failed", reason: "invalidToken", message: null };
    if (server.apiVersion < 9) return { kind: "failed", reason: "ngxVersionTooOld", message: server.version };
    const account: Account = {
      id: this.#accountId("paperlessNgx", instanceUrl, user.id),
      kind: "paperlessNgx",
      instanceUrl,
      userId: String(user.id),
      displayName: user.displayName,
    };
    this.state.account = account;
    this.state.instanceKind = "paperlessNgx";
    this.state.archiveMode = null;
    this.state.instanceVersion = server.version;
    return this.statusFor(account);
  }

  async pickFolder(_title: string): Promise<string | null> {
    return this.state.pickedFolder;
  }

  async listWatchedFolders(): Promise<WatchedFolder[]> {
    await this.delay();
    return structuredClone(this.state.watchedFolders);
  }

  /** Refuses overlaps like the Rust `watched_folders::check_overlap` (paths compared lexically). */
  async addWatchedFolder(input: string): Promise<AddFolderOutcome> {
    await this.delay();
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
      counts: { pending: 0, synchronized: 0, duplicate: 0, failed: 0 },
      available: true,
    };
    this.state.watchedFolders.push(folder);
    return { kind: "added", folder: structuredClone(folder) };
  }

  async removeWatchedFolder(id: number): Promise<void> {
    await this.delay();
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
    for (const listener of this.#folderListeners) listener();
  }

  /** Normalises and refuses like the Rust `exclusions::normalize_patterns` (simplified). */
  async setExclusionPatterns(folderId: number, patterns: string[]): Promise<ExclusionOutcome> {
    await this.delay();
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

  async getSyncPaused(): Promise<boolean> {
    return this.state.syncPaused;
  }

  async pauseSync(): Promise<void> {
    this.state.syncPaused = true;
    this.setSyncStatus("paused");
  }

  async resumeSync(): Promise<void> {
    this.state.syncPaused = false;
    this.setSyncStatus("synchronized");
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
    await this.delay();
    return {
      kind: this.state.instanceKind,
      archiveMode: this.state.archiveMode,
      version: this.state.instanceVersion,
      tikaEnabled: this.state.tikaEnabled,
    };
  }

  async setTikaEnabled(enabled: boolean): Promise<void> {
    await this.delay();
    this.state.tikaEnabled = enabled;
    this.state.rescans += 1;
  }

  async openRepository(): Promise<void> {
    this.state.repositoryOpened += 1;
  }

  async openLogFolder(): Promise<void> {
    this.state.logFolderOpened += 1;
  }

  async checkForUpdate(): Promise<AvailableUpdate | null> {
    await this.delay();
    this.state.updateChecks += 1;
    if (this.state.updateCheckFails) throw new Error("latest.json could not be read");
    return this.state.availableUpdate ? { ...this.state.availableUpdate } : null;
  }

  /** Like the backend: pauses Synchronization (and remembers to resume it). */
  async prepareUpdate(): Promise<void> {
    await this.delay();
    if (this.state.prepareUpdateFails) throw "uploads are still running";
    this.state.updateSteps.push("prepared");
    if (!this.state.syncPaused) {
      this.#resumeAfterUpdate = true;
      await this.pauseSync();
    }
  }

  /** Plays a download of 3 chunks of 1 MB, then installs. */
  async installUpdate(onEvent: (event: UpdateDownloadEvent) => void): Promise<void> {
    if (!this.state.availableUpdate) throw new Error("no update to install: check for updates first");
    const chunk = 1_000_000;
    onEvent({ kind: "started", contentLength: 3 * chunk });
    for (let index = 0; index < 3; index += 1) {
      await this.delay();
      onEvent({ kind: "progress", chunkLength: chunk });
      if (this.state.updateInstallFails && index === 1) throw new Error("signature mismatch");
    }
    onEvent({ kind: "finished" });
    await this.delay();
    this.state.updateSteps.push("installed");
  }

  async abandonUpdate(): Promise<void> {
    this.state.updateSteps.push("abandoned");
    if (this.#resumeAfterUpdate) {
      this.#resumeAfterUpdate = false;
      await this.resumeSync();
    }
  }

  async relaunch(): Promise<void> {
    this.state.updateSteps.push("relaunched");
  }

  #resumeAfterUpdate = false;

  async listFailedSynchronizations(): Promise<FailedSynchronization[]> {
    await this.delay();
    return structuredClone(this.state.failedSynchronizations);
  }

  /** Like the backend: the rows go back to pending (the folder counts move along). */
  async retryFailedSynchronizations(ids?: number[]): Promise<number> {
    await this.delay();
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
    if (this.state.fileManagerFailure !== null) return { kind: "failed", message: this.state.fileManagerFailure };
    this.state.revealed.push(id);
    return { kind: "shown" };
  }

  async listActivity(): Promise<ActivityEntry[]> {
    await this.delay();
    return structuredClone(this.state.activity);
  }

  async openDocument(documentId: number): Promise<void> {
    this.state.openedDocuments.push(documentId);
  }

  async getPreferences(): Promise<Preferences> {
    return { ...this.state.preferences };
  }

  /**
   * Like the backend: a parallelism outside 1..8 is refused, and nothing is stored when the login
   * item cannot be changed.
   */
  async setPreferences(preferences: Preferences): Promise<Preferences> {
    await this.delay();
    const parallelism = preferences.uploadParallelism;
    if (!Number.isInteger(parallelism) || parallelism < 1 || parallelism > 8) {
      throw `upload parallelism must be between 1 and 8, not ${parallelism}`;
    }
    if (this.state.loginItemRefused && preferences.startWithSystem !== this.state.preferences.startWithSystem) {
      throw "the system did not turn on starting with the system";
    }
    this.state.preferences = { ...preferences };
    return { ...preferences };
  }

  /** Test and demo hook: the backend reports a new overall state (e.g. `offline`). */
  setSyncStatus(status: SyncStatus): void {
    if (this.state.syncStatus === status) return;
    this.state.syncStatus = status;
    for (const listener of this.#statusListeners) listener(status);
  }

  /** Lets every open two-factor ticket expire, like the Instance after a few minutes. */
  expireTickets(): void {
    this.#tickets.clear();
  }

  private signedIn(url: string, user: FakeUser): SignInOutcome {
    const instanceUrl = normaliseUrl(url);
    const account: Account = {
      id: this.#accountId("paperlessAi", instanceUrl, user.id),
      kind: "paperlessAi",
      instanceUrl,
      userId: String(user.id),
      displayName: user.displayName ?? user.username,
    };
    this.state.account = account;
    const check = this.state.instances[account.instanceUrl] ?? demoCheck(account.instanceUrl);
    if (check.kind === "connected" && check.instanceKind === "paperlessAi") {
      this.state.instanceKind = "paperlessAi";
      this.state.archiveMode = "builtin";
      this.state.instanceVersion = check.version;
      // `switched`: the app restarts later and this Paperless-AI's session then reports that its
      // archive moved to Paperless-ngx (the start check stops Synchronization).
      if (new URL(account.instanceUrl).hostname.includes("switched")) {
        this.state.archiveMode = "paperless";
        this.setSyncStatus("companionMode");
      }
      // `http://away.local`: the computer moves to a network where the name is not local.
      if (!check.encrypted && new URL(account.instanceUrl).hostname.includes("away")) {
        this.setSyncStatus("httpRefused");
      }
    }
    return this.statusFor(account);
  }

  /** Like the Rust `Accounts::status`: a host with `broken` has an Account database that cannot be opened. */
  private statusFor(account: Account): Exclude<AccountStatus, { kind: "signedOut" }> {
    return { kind: hostOf(account.instanceUrl).includes("broken") ? "unavailable" : "signedIn", account };
  }

  private delay(): Promise<void> {
    if (this.state.latencyMs <= 0) return Promise.resolve();
    return new Promise((resolve) => setTimeout(resolve, this.state.latencyMs));
  }
}

/** The same normalisation as the Rust `normalise_url`. */
export function normaliseUrl(input: string): string {
  const trimmed = input.trim();
  const withScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(trimmed) ? trimmed : `https://${trimmed}`;
  let canonical = withScheme;
  try {
    // Scheme and host in lower case, no default port.
    const url = new URL(withScheme);
    if (url.protocol === "http:" || url.protocol === "https:") canonical = url.href;
  } catch {
    // Not a web address: the check refuses it.
  }
  return canonical.replace(/\/+$/, "");
}

/** A demo Paperless-ngx server, as it reveals itself once an API Token is entered. */
export interface DemoNgxServer {
  /** The Paperless-ngx version (`X-Version`). */
  version: string;
  /** The server's highest API version (`X-Api-Version`); below 9 is too old. */
  apiVersion: number;
}

/**
 * The Paperless-ngx server behind a demo address: a host containing `ngx2` is 2.16.3 (API 9),
 * `ngxold` is 2.15.3 (API 8, too old), any other host containing `ngx` is 3.5.1 (API 10).
 * `null` for every other host.
 */
export function demoNgxServer(url: string): DemoNgxServer | null {
  let host: string;
  try {
    host = new URL(url).hostname.toLowerCase();
  } catch {
    return null;
  }
  if (!host.includes("ngx")) return null;
  if (host.includes("ngxold")) return { version: "2.15.3", apiVersion: 8 };
  if (host.includes("ngx2")) return { version: "2.16.3", apiVersion: 9 };
  return { version: "3.5.1", apiVersion: 10 };
}

/**
 * Answers for addresses without a fixed answer, so every message can be seen in a browser:
 * a host containing `ngx` is Paperless-ngx (see `demoNgxServer`), `badhost` is a Paperless-ngx
 * refusing the host name, `old` is too old,
 * `setup` has no archive, `missing` is neither, and `http://` is refused unless the host looks
 * local. Anything else is Paperless-AI with the Built-in Archive.
 */
export function demoCheck(url: string): InstanceCheck {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return { kind: "notFound" };
  }
  const host = parsed.hostname.toLowerCase();
  if (!["http:", "https:"].includes(parsed.protocol) || host === "" || host.includes("missing")) {
    return { kind: "notFound" };
  }
  const encrypted = parsed.protocol === "https:";
  if (!encrypted && !looksLocal(host)) return { kind: "httpRefused" };
  if (demoNgxServer(url)) return { kind: "connected", url, instanceKind: "paperlessNgx", encrypted, version: null };
  if (host.includes("badhost")) return { kind: "hostNotAllowed", host };
  if (host.includes("old")) return { kind: "versionTooOld", found: "4.8.2" };
  if (host.includes("setup")) return { kind: "archiveNotSetUp" };
  return { kind: "connected", url, instanceKind: "paperlessAi", encrypted, version: "4.9.0" };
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

function hostOf(url: string): string {
  try {
    return new URL(normaliseUrl(url)).hostname.toLowerCase();
  } catch {
    return "";
  }
}

function looksLocal(host: string): boolean {
  return (
    host === "localhost" ||
    !host.includes(".") ||
    /\.(local|lan|home\.arpa|localhost)$/.test(host) ||
    /^(127\.|10\.|192\.168\.|169\.254\.|172\.(1[6-9]|2\d|3[01])\.)/.test(host)
  );
}
