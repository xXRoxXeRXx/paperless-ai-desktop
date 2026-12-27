import { DEFAULT_PREFERENCES } from "../settings/preferences";
import { FakeAccount, type FakeAccountHost, type FakeAccountState } from "./fake-account";
import type {
  Account,
  AccountEntry,
  AccountPorts,
  ActivityEntry,
  AddFolderOutcome,
  ApiKeySignIn,
  ApiTokenSignIn,
  AvailableUpdate,
  BrowserAnswer,
  CertificateInfo,
  CertificateProblem,
  CodeSignIn,
  ConnectionOptions,
  DesktopAdapter,
  ExclusionOutcome,
  FailedSynchronization,
  InstanceCheck,
  InstanceInfo,
  InstanceKind,
  NgxPasswordSignIn,
  PasswordSignIn,
  Preferences,
  ReadCertificate,
  RevealOutcome,
  SendReport,
  SharedFolder,
  SignInFailure,
  SignInOutcome,
  SignInTarget,
  SignInProvider,
  SingleSignOnCode,
  SingleSignOnRequest,
  StoredOptions,
  SyncProgress,
  SyncStatus,
  TagOutcome,
  UpdateDownloadEvent,
  WatchedFolder,
} from "./desktop-adapter";
import { DEMO_CERTIFICATE_FILE, demoCertificateProblem, readDemoCertificate } from "./fake-certificate";
import { demoProxyRefuses, resolveProxyHeaders, type FakeProxyHeaders } from "./fake-proxy";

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

/**
 * The demo Paperless-ngx users for the password sign-in, which answers their API Token: the same
 * names, password and two-factor code as `DEMO_USERS`.
 */
export const DEMO_NGX_USERS: Record<string, { password: string; twoFactorCode?: string; apiToken: string }> = {
  anna: { password: FAKE_PASSWORD, apiToken: "ngx_demo_anna" },
  bob: { password: FAKE_PASSWORD, twoFactorCode: "123456", apiToken: "ngx_demo_bob" },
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
    tag: "Paperless Desktop",
    tagRefused: false,
    available: true,
  },
  {
    id: 2,
    path: "/media/anna/USB-STICK/Scans",
    exclusionPatterns: [],
    tag: null,
    tagRefused: false,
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

/** The options as the fake keeps them for an Account. */
interface FakeSignInOptions {
  headers: FakeProxyHeaders;
  certificate: CertificateInfo | null;
}

const CERTIFICATE_FAILURES: Record<CertificateProblem, SignInFailure> = {
  missing: "clientCertificateMissing",
  refused: "clientCertificateRefused",
  expired: "clientCertificateExpired",
};

type AppMethod = Exclude<keyof DesktopAdapter, "forAccount">;

/**
 * Every method of the adapter itself, so the fake can make any of them fail or wait
 * (`ACCOUNT_METHODS` lists those of an Account). A method added to the interface fails to compile
 * here until it is listed.
 */
const APP_METHODS: Record<AppMethod, true> = {
  getAppVersion: true,
  checkInstance: true,
  getStoredOptions: true,
  pickClientCertificateFile: true,
  readClientCertificate: true,
  forgetClientCertificates: true,
  getDefaultDeviceName: true,
  listAccounts: true,
  signIn: true,
  signInWithCode: true,
  signInWithApiKey: true,
  signInWithApiToken: true,
  signInWithNgxPassword: true,
  waitForSingleSignOn: true,
  continueSingleSignOn: true,
  openSingleSignOnAgain: true,
  stopSingleSignOn: true,
  finishSingleSignOn: true,
  confirmSingleSignOn: true,
  getSingleSignOnAddress: true,
  acceptOtherUser: true,
  declineOtherUser: true,
  onOtherUserDeclined: true,
  signOut: true,
  removeAccount: true,
  onAccountsChanged: true,
  openRepository: true,
  openIssues: true,
  openLogFolder: true,
  takeFilesToSend: true,
  onFilesToSend: true,
  updatesItself: true,
  checkForUpdate: true,
  prepareUpdate: true,
  installUpdate: true,
  abandonUpdate: true,
  relaunch: true,
  getPreferences: true,
  setPreferences: true,
};

export type AdapterMethod = AppMethod | keyof AccountPorts;

/** App-wide state of the fake; `FakeAccountState` is what belongs to one Account. */
export interface FakeDesktopState {
  appVersion: string;
  deviceName: string;
  users: FakeUser[];
  /** Valid personal API Keys: key -> user id. */
  apiKeys: Record<string, number>;
  /** Valid Paperless-ngx API Tokens: token -> user. */
  apiTokens: Record<string, { id: number; displayName: string }>;
  /**
   * Whether the Instance refuses password sign-in. In the browser, an address whose host contains
   * `sso` but not `appsso` behaves like this as well.
   */
  passwordLoginDisabled: boolean;
  /** Fixed answers of `checkInstance`, by normalised address. Other addresses follow `demoCheck`. */
  instances: Record<string, InstanceCheck>;
  /** How often "Repository" in Info was opened. */
  repositoryOpened: number;
  /** How often "Report an issue" in Info was opened. */
  issuesOpened: number;
  /** How often "Open log folder" was used. */
  logFolderOpened: number;
  /** Stored settings, as in the app database. */
  preferences: Preferences;
  /** The system refuses to change the login item ("Start with the system"). */
  loginItemRefused: boolean;
  /** `false` plays the copy from the Microsoft Store. */
  updatesItself: boolean;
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
  /** "Show in folder" cannot open the file manager: it answers `failed` with this message. */
  fileManagerFailure: string | null;
  /** What the folder picker returns; `null` acts as if the user cancelled. */
  pickedFolder: string | null;
  /** What the dialog for a Client Certificate answers. */
  pickedCertificateFile: string | null;
  /** After how long the browser returns from a single sign-on; `null`: only by `returnFromBrowser`. */
  browserReturnMs: number | null;
  /** Simulated time a backend call takes, so `npm run dev` shows loading states. */
  latencyMs: number;
}

/**
 * What the fake starts from; tests override what they need. Either `accounts`, or the state of a
 * single Account: of `account`, or without one, of the first Account that signs in.
 */
export type FakeOptions = Partial<FakeDesktopState> &
  Partial<Omit<FakeAccountState, "signedIn">> & { accounts?: Partial<FakeAccountState>[] };

/** The options that describe the single Account; one that is missing here fails to compile. */
const ACCOUNT_OPTIONS = new Set<string>(
  Object.keys({
    instanceKind: true,
    archiveMode: true,
    instanceVersion: true,
    tikaEnabled: true,
    rescans: true,
    syncPaused: true,
    syncStatus: true,
    watchedFolders: true,
    failedSynchronizations: true,
    activity: true,
    openedDocuments: true,
    revealed: true,
    missingFiles: true,
  } satisfies Record<Exclude<keyof FakeAccountState, "account" | "signedIn">, true>),
);

/**
 * An in-memory backend for `npm run dev` in a browser and for tests.
 *
 * Tests talk to it as the app does, through the `DesktopAdapter` methods, and do not read or
 * write `state`:
 * - set up with the constructor's options, or with adapter calls (`setPreferences`, a sign-in);
 * - check what happened with adapter calls (`getPreferences`, `listAccounts`, …), or with
 *   `vi.spyOn` for commands that answer nothing (`openLogFolder`);
 * - play a backend that fails with `failNext` / `failAlways`, or that answers late with
 *   `holdNext` / `holdAll`;
 * - play what the backend or the user does on their own with the test hooks: `setSyncStatus`,
 *   `emitSyncProgress`, `setFolderAvailable`, `storeInstanceInfo`,
 *   `recordActivity`, `recordFailedSynchronizations`, `setPickedFolder`,
 *   `setFileManagerFailure`, `expireTickets`, `sendFromFileManager`.
 *
 * Each Account has its own state: `forAccount(id)` answers its ports and hooks. The fake's own
 * ports and hooks are those of the current Account: the one signed in last.
 */
export class FakeDesktopAdapter implements DesktopAdapter, AccountPorts {
  /** The fake's internals: the browser demo uses them; tests should not (see above). */
  readonly state: FakeDesktopState;
  /** Methods that fail: once (`failNext`) or until the end of the test (`failAlways`). */
  readonly #failures = new Map<AdapterMethod, { error: unknown; once: boolean }>();
  /** Methods whose answers wait until the test releases them: the next one, or all. */
  readonly #holds = new Map<AdapterMethod, { released: Promise<void>; once: boolean }>();

  readonly #host: FakeAccountHost;
  /** In the order they were added; the first may be a stand-in no Account has signed in to yet. */
  readonly #accounts: FakeAccount[];
  /** The Account signed in last; after its sign-out the first one still signed in, if any. */
  #current: FakeAccount;

  constructor(options: FakeOptions = {}) {
    const { accounts, account = null, ...rest } = options;
    const single: Partial<FakeAccountState> = {};
    const initial: Partial<FakeDesktopState> = {};
    for (const [key, value] of Object.entries(rest)) {
      Object.assign(ACCOUNT_OPTIONS.has(key) ? single : initial, { [key]: value });
    }
    this.state = {
      appVersion: "0.0.0-dev",
      deviceName: "Paperless-AI Desktop (fake-pc)",
      users: DEMO_USERS,
      apiKeys: DEMO_API_KEYS,
      apiTokens: DEMO_API_TOKENS,
      passwordLoginDisabled: false,
      instances: {},
      repositoryOpened: 0,
      issuesOpened: 0,
      logFolderOpened: 0,
      preferences: { ...DEFAULT_PREFERENCES },
      loginItemRefused: false,
      updatesItself: true,
      availableUpdate: null,
      updateChecks: 0,
      updateCheckFails: false,
      prepareUpdateFails: false,
      updateInstallFails: false,
      updateSteps: [],
      fileManagerFailure: null,
      pickedFolder: DEMO_PICKED_FOLDER,
      pickedCertificateFile: DEMO_CERTIFICATE_FILE,
      browserReturnMs: null,
      latencyMs: 0,
      ...initial,
    };
    this.#host = {
      delay: () => this.delay(),
      pickedFolder: () => this.state.pickedFolder,
      fileManagerFailure: () => this.state.fileManagerFailure,
      watchedFoldersOf: async (accountId) => structuredClone(await this.forAccount(accountId).listWatchedFolders()),
      othersOnInstanceOf: ({ id, kind, instanceUrl }) =>
        this.#accounts.flatMap(({ state }) => {
          const { account } = state;
          if (!account || account.id === id || isBroken(account)) return [];
          return account.kind === kind && account.instanceUrl === instanceUrl ? [state] : [];
        }),
      call: (name, method, args) => this.#call(name, method, args),
    };
    const seeds = accounts ?? [{ ...single, signedIn: account !== null, account }];
    this.#accounts = seeds.map((seed) => new FakeAccount(this.#host, seed));
    // Always one, so that the fake's own ports answer before an Account signs in.
    if (this.#accounts.length === 0) this.#accounts.push(new FakeAccount(this.#host));
    this.#current = this.#firstSignedIn() ?? this.#accounts[0];
    for (const name of Object.keys(APP_METHODS) as AppMethod[]) {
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

  /** Test and demo hook: what the user picks in the next folder picker; `null` cancels. */
  setPickedFolder(path: string | null): void {
    this.state.pickedFolder = path;
  }

  /** Test and demo hook: "Show in folder" cannot open the file manager (`null`: it can again). */
  setFileManagerFailure(message: string | null): void {
    this.state.fileManagerFailure = message;
  }

  #filesToSend: string[] = [];
  readonly #sendListeners = new Set<() => void>();

  async takeFilesToSend(): Promise<string[]> {
    return this.#filesToSend.splice(0);
  }

  async onFilesToSend(handler: () => void): Promise<() => void> {
    this.#sendListeners.add(handler);
    return () => this.#sendListeners.delete(handler);
  }

  /** Test and demo hook: the user sends files from the file manager. */
  sendFromFileManager(paths: string[]): void {
    this.#filesToSend.push(...paths);
    for (const listener of this.#sendListeners) listener();
  }

  /** Open two-factor tickets: ticket -> user. */
  readonly #tickets = new Map<string, FakeUser>();
  #issued = 0;
  /** Device names sent with sign-in requests, for tests. */
  readonly deviceNames: string[] = [];

  async getAppVersion(): Promise<string> {
    return this.state.appVersion;
  }

  /** The advanced sign-in options of each Account, by its id. */
  readonly #storedOptions = new Map<number, FakeSignInOptions>();
  /** The Client Certificates read on the connect screen, by their ids. */
  readonly #checkedCertificates = new Map<number, CertificateInfo>();

  async getStoredOptions(accountId: number): Promise<StoredOptions> {
    const stored = this.#storedOptions.get(accountId);
    return {
      proxyHeaderNames: [...(stored?.headers.values() ?? [])].map(({ name }) => name),
      clientCertificate: stored?.certificate ?? null,
    };
  }

  async pickClientCertificateFile(_title: string): Promise<string | null> {
    return this.state.pickedCertificateFile;
  }

  async readClientCertificate(_path: string, password: string, inUse: number | null): Promise<ReadCertificate> {
    await this.delay();
    const read = readDemoCertificate(++this.#issued, password);
    if (read.kind === "read") {
      for (const id of this.#checkedCertificates.keys()) if (id !== inUse) this.#checkedCertificates.delete(id);
      this.#checkedCertificates.set(read.id, read.info);
    }
    return read;
  }

  async forgetClientCertificates(): Promise<void> {
    this.#checkedCertificates.clear();
  }

  /** Like the Rust `EnteredOptions::resolve`. */
  #resolveOptions({ accountId, options }: ConnectionOptions): FakeSignInOptions | InstanceCheck {
    const stored = this.#storedOptions.get(accountId ?? 0);
    const resolved = resolveProxyHeaders(options?.proxyHeaders ?? [], stored?.headers);
    if ("problem" in resolved) return { kind: "invalidProxyHeader", ...resolved };
    const entered = options?.clientCertificate ?? { kind: "none" };
    let certificate: CertificateInfo | null = null;
    if (entered.kind === "stored") certificate = stored?.certificate ?? null;
    if (entered.kind === "checked") {
      certificate = this.#checkedCertificates.get(entered.id) ?? null;
      if (!certificate) return { kind: "certificateGone" };
    }
    return { headers: resolved.headers, certificate };
  }

  /** The demo server or proxy in front of the Instance does not let this sign-in through. */
  #refusedOnTheWay(target: SignInTarget): SignInOutcome | null {
    const failed = (reason: SignInFailure): SignInOutcome => ({ kind: "failed", reason, message: null });
    const resolved = this.#resolveOptions(target);
    if ("kind" in resolved) {
      return failed(resolved.kind === "certificateGone" ? "certificateGone" : "refused");
    }
    const host = hostOf(target.url);
    const problem = demoCertificateProblem(host, resolved.certificate);
    if (problem) return failed(CERTIFICATE_FAILURES[problem]);
    return demoProxyRefuses(host, resolved.headers) ? failed("proxyRefused") : null;
  }

  async checkInstance(input: string, options: ConnectionOptions = {}): Promise<InstanceCheck> {
    await this.delay();
    const url = normaliseUrl(input);
    const resolved = this.#resolveOptions(options);
    if ("kind" in resolved) return resolved;
    const problem = demoCertificateProblem(hostOf(url), resolved.certificate);
    if (problem) return { kind: "clientCertificate", problem };
    if (demoProxyRefuses(hostOf(url), resolved.headers)) return { kind: "proxyAnswers" };
    return this.state.instances[url] ?? demoCheck(url);
  }

  async getDefaultDeviceName(): Promise<string> {
    return this.state.deviceName;
  }

  async listAccounts(): Promise<AccountEntry[]> {
    return this.#accounts.flatMap(({ state: { account, signedIn } }) => {
      if (!account) return [];
      const state = isBroken(account) ? "unavailable" : signedIn ? "signedIn" : "signedOut";
      return [{ account: { ...account }, state, signedIn } as const];
    });
  }

  /** Like the backend: the Account keeps its state. */
  async signOut(accountId = this.#current.state.account?.id): Promise<void> {
    await this.delay();
    const entry = this.#accounts.find((candidate) => candidate.state.account?.id === accountId);
    if (!entry?.state.signedIn || accountId === undefined) return;
    this.#storedOptions.delete(accountId);
    entry.credentialsChanged(false);
    if (entry === this.#current) this.#current = this.#firstSignedIn() ?? entry;
    this.#accountsChanged();
  }

  /** The highest id of a removed Account: ids are never reused. */
  #lastRemovedId = 0;

  /** Like the backend: nothing of the Account is left. */
  async removeAccount(accountId: number): Promise<void> {
    await this.delay();
    const index = this.#accounts.findIndex((candidate) => candidate.state.account?.id === accountId);
    if (index < 0) return;
    const [removed] = this.#accounts.splice(index, 1);
    this.#storedOptions.delete(accountId);
    this.#lastRemovedId = Math.max(this.#lastRemovedId, accountId);
    // Always one, as in the constructor.
    if (this.#accounts.length === 0) this.#accounts.push(new FakeAccount(this.#host));
    if (removed === this.#current) this.#current = this.#firstSignedIn() ?? this.#accounts[0];
    this.#accountsChanged();
  }

  #firstSignedIn(): FakeAccount | undefined {
    return this.#accounts.find((entry) => entry.state.signedIn);
  }

  readonly #accountListeners = new Set<() => void>();

  async onAccountsChanged(handler: () => void): Promise<() => void> {
    this.#accountListeners.add(handler);
    return () => this.#accountListeners.delete(handler);
  }

  /** Test and demo hook: the keyring, locked so far, is unlocked and holds `account`. */
  unlockKeyring(account: Account): void {
    this.#makeCurrent(account);
    this.#accountsChanged();
  }

  #accountsChanged(): void {
    for (const listener of this.#accountListeners) listener();
  }

  /**
   * The Account `accountId` with its hooks, e.g. `forAccount(2).setSyncStatus("offline")`. Its
   * commands fail for an unknown Account and for one whose database cannot be opened.
   */
  forAccount(accountId: number): FakeAccount {
    const entry = this.#accounts.find((candidate) => candidate.state.account?.id === accountId);
    if (entry && !isBroken(entry.state.account!)) return entry;
    return new FakeAccount(this.#host, entry?.state, accountId);
  }

  // The ports and hooks of the current Account, for tests with one Account.

  pickFolder(title: string): Promise<string | null> {
    return this.#current.pickFolder(title);
  }

  listWatchedFolders(): Promise<WatchedFolder[]> {
    return this.#current.listWatchedFolders();
  }

  addWatchedFolder(path: string, tag: string | null = null): Promise<AddFolderOutcome> {
    return this.#current.addWatchedFolder(path, tag);
  }

  findSharedFolders(path: string): Promise<SharedFolder[]> {
    return this.#current.findSharedFolders(path);
  }

  findSharedFoldersToCopy(sourceAccountId: number): Promise<SharedFolder[]> {
    return this.#current.findSharedFoldersToCopy(sourceAccountId);
  }

  copyWatchedFoldersFrom(sourceAccountId: number): Promise<void> {
    return this.#current.copyWatchedFoldersFrom(sourceAccountId);
  }

  removeWatchedFolder(id: number): Promise<void> {
    return this.#current.removeWatchedFolder(id);
  }

  onWatchedFoldersChanged(handler: () => void): Promise<() => void> {
    return this.#current.onWatchedFoldersChanged(handler);
  }

  setExclusionPatterns(folderId: number, patterns: string[]): Promise<ExclusionOutcome> {
    return this.#current.setExclusionPatterns(folderId, patterns);
  }

  setFolderTag(folderId: number, tag: string | null): Promise<TagOutcome> {
    return this.#current.setFolderTag(folderId, tag);
  }

  getSyncPaused(): Promise<boolean> {
    return this.#current.getSyncPaused();
  }

  pauseSync(): Promise<void> {
    return this.#current.pauseSync();
  }

  resumeSync(): Promise<void> {
    return this.#current.resumeSync();
  }

  getSyncStatus(): Promise<SyncStatus> {
    return this.#current.getSyncStatus();
  }

  onSyncStatusChanged(handler: (status: SyncStatus) => void): Promise<() => void> {
    return this.#current.onSyncStatusChanged(handler);
  }

  onSyncProgress(handler: (progress: SyncProgress) => void): Promise<() => void> {
    return this.#current.onSyncProgress(handler);
  }

  getInstanceInfo(): Promise<InstanceInfo> {
    return this.#current.getInstanceInfo();
  }

  setTikaEnabled(enabled: boolean): Promise<void> {
    return this.#current.setTikaEnabled(enabled);
  }

  listFailedSynchronizations(): Promise<FailedSynchronization[]> {
    return this.#current.listFailedSynchronizations();
  }

  retryFailedSynchronizations(ids?: number[]): Promise<number> {
    return this.#current.retryFailedSynchronizations(ids);
  }

  revealLocalFile(id: number): Promise<RevealOutcome> {
    return this.#current.revealLocalFile(id);
  }

  forgetSentFile(id: number): Promise<void> {
    return this.#current.forgetSentFile(id);
  }

  sendFiles(paths: string[]): Promise<SendReport> {
    return this.#current.sendFiles(paths);
  }

  listActivity(): Promise<ActivityEntry[]> {
    return this.#current.listActivity();
  }

  openDocument(documentId: number): Promise<void> {
    return this.#current.openDocument(documentId);
  }

  recordActivity(entry: ActivityEntry): void {
    this.#current.recordActivity(entry);
  }

  recordFailedSynchronizations(items: FailedSynchronization[]): void {
    this.#current.recordFailedSynchronizations(items);
  }

  forgetFailedSynchronizations(ids: number[]): void {
    this.#current.forgetFailedSynchronizations(ids);
  }

  storeInstanceInfo(info: Partial<Pick<InstanceInfo, "version" | "archiveMode">>): void {
    this.#current.storeInstanceInfo(info);
  }

  setFolderAvailable(id: number, available: boolean): void {
    this.#current.setFolderAvailable(id, available);
  }

  /** Test and demo hook: an upload from the folder went without its tag. */
  refuseFolderTag(id: number): void {
    this.#current.refuseFolderTag(id);
  }

  emitSyncProgress(progress: SyncProgress): void {
    this.#current.emitSyncProgress(progress);
  }

  setSyncStatus(status: SyncStatus): void {
    this.#current.setSyncStatus(status);
  }

  async signIn(request: PasswordSignIn): Promise<SignInOutcome> {
    const { url, username, password, deviceName } = request;
    await this.delay();
    const refused = this.#refusedOnTheWay(request);
    if (refused) return refused;
    this.deviceNames.push(deviceName);
    if (this.state.passwordLoginDisabled || withoutPassword(hostOf(url))) {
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
    return this.signedIn(request, user);
  }

  async signInWithCode(request: CodeSignIn): Promise<SignInOutcome> {
    const { ticket, code, deviceName } = request;
    await this.delay();
    const refused = this.#refusedOnTheWay(request);
    if (refused) return refused;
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
    return this.signedIn(request, user);
  }

  async signInWithApiKey(request: ApiKeySignIn): Promise<SignInOutcome> {
    await this.delay();
    const refused = this.#refusedOnTheWay(request);
    if (refused) return refused;
    const key = request.apiKey.trim();
    if (key === LEGACY_API_KEY) return { kind: "failed", reason: "notPersonalKey", message: null };
    const user = this.state.users.find((candidate) => candidate.id === this.state.apiKeys[key]);
    if (!user) return { kind: "failed", reason: "invalidKey", message: null };
    return this.signedIn(request, user);
  }

  async signInWithNgxPassword(request: NgxPasswordSignIn): Promise<SignInOutcome> {
    const { username, password, code, ...target } = request;
    await this.delay();
    const refused = this.#refusedOnTheWay(request);
    if (refused) return refused;
    const host = hostOf(target.url);
    if (host.includes("badhost")) return { kind: "failed", reason: "hostNotAllowed", message: host };
    const user = DEMO_NGX_USERS[username.trim()];
    // As Paperless-ngx: no ticket, so the password is checked again together with the code.
    if (!user || user.password !== password) return { kind: "failed", reason: "wrongCredentials", message: null };
    if (user.twoFactorCode && !code?.trim()) return { kind: "codeRequired" };
    if (user.twoFactorCode && code?.trim() !== user.twoFactorCode) {
      return { kind: "failed", reason: "wrongCode", message: null };
    }
    return this.#signInWithToken({ ...target, apiToken: user.apiToken });
  }

  async signInWithApiToken(request: ApiTokenSignIn): Promise<SignInOutcome> {
    await this.delay();
    return this.#refusedOnTheWay(request) ?? this.#signInWithToken(request);
  }

  #signInWithToken({ apiToken, ...target }: ApiTokenSignIn): SignInOutcome {
    const { url } = target;
    const instanceUrl = normaliseUrl(url);
    const host = new URL(instanceUrl).hostname;
    if (host.includes("badhost")) return { kind: "failed", reason: "hostNotAllowed", message: host };
    const server = demoNgxServer(instanceUrl);
    if (!server) return { kind: "failed", reason: "unreachable", message: null };
    const user = this.state.apiTokens[apiToken.trim()];
    // As Paperless-ngx: the token is checked before the version headers are sent.
    if (!user) return { kind: "failed", reason: "invalidToken", message: null };
    if (server.apiVersion < 9) return { kind: "failed", reason: "ngxVersionTooOld", message: server.version };
    return this.#complete(target, "paperlessNgx", instanceUrl, user.id, user.displayName, (entry) => {
      entry.state.instanceKind = "paperlessNgx";
      entry.state.archiveMode = null;
      entry.state.instanceVersion = server.version;
    });
  }

  /** The single sign-on that waits for the browser, and the one it returned from. */
  #waitingSso: { request: SingleSignOnRequest; answer: (answer: BrowserAnswer) => void } | null = null;
  #returnedSso: SingleSignOnRequest | null = null;
  /** The one whose identity provider the user has not confirmed yet. */
  #heldSso: SingleSignOnRequest | null = null;

  async waitForSingleSignOn(request: SingleSignOnRequest): Promise<BrowserAnswer> {
    void this.stopSingleSignOn();
    if (request.provider === undefined) return this.#openBrowser(request);
    this.#heldSso = request;
    return { kind: "confirm", hosts: DEMO_PROVIDER_HOSTS[request.provider] ?? [] };
  }

  async continueSingleSignOn(): Promise<BrowserAnswer> {
    const request = this.#heldSso;
    this.#heldSso = null;
    return request ? this.#openBrowser(request) : { kind: "stopped" };
  }

  #openBrowser(request: SingleSignOnRequest): Promise<BrowserAnswer> {
    const waiting = new Promise<BrowserAnswer>((answer) => (this.#waitingSso = { request, answer }));
    const current = this.#waitingSso;
    const answer = demoBrowserAnswer(hostOf(request.url), request.provider !== undefined);
    if (this.state.browserReturnMs !== null && answer) {
      setTimeout(() => {
        if (this.#waitingSso === current) this.returnFromBrowser(answer);
      }, this.state.browserReturnMs);
    }
    return waiting;
  }

  /** Test and demo hook: the browser returns to the app. Without a waiting sign-in it does nothing. */
  returnFromBrowser(answer: BrowserAnswer = { kind: "returned" }): void {
    const waiting = this.#waitingSso;
    if (!waiting) return;
    this.#waitingSso = null;
    if (answer.kind === "returned") this.#returnedSso = waiting.request;
    waiting.answer(answer);
  }

  async openSingleSignOnAgain(): Promise<boolean> {
    return true;
  }

  async stopSingleSignOn(): Promise<void> {
    this.#heldSso = null;
    this.returnFromBrowser({ kind: "stopped" });
    this.#returnedSso = null;
  }

  async finishSingleSignOn(): Promise<SignInOutcome> {
    const request = this.#returnedSso;
    this.#returnedSso = null;
    await this.delay();
    if (!request || hostOf(request.url).includes("late")) {
      return { kind: "failed", reason: "ssoExpired", message: null };
    }
    this.deviceNames.push(request.deviceName);
    const refused = this.#refusedOnTheWay(request);
    if (refused) return refused;
    if (request.provider === undefined) return this.signedIn(request, this.state.users[0]);
    const host = hostOf(request.url);
    if (host.includes("tokenrefused")) return { kind: "failed", reason: "ssoTokenRefused", message: null };
    if (host.includes("nouser")) return { kind: "failed", reason: "ssoNoAccount", message: null };
    if (host.includes("mfa")) {
      this.#ssoTicket = `session-${++this.#issued}`;
      return { kind: "twoFactor", ticket: this.#ssoTicket };
    }
    return this.#signInWithToken({ ...request, apiToken: DEMO_NGX_USERS.anna.apiToken });
  }

  /** The Paperless-ngx session that waits for the two-factor code of `bob`. */
  #ssoTicket: string | null = null;

  async confirmSingleSignOn(request: SingleSignOnCode): Promise<SignInOutcome> {
    const { ticket, code, ...target } = request;
    await this.delay();
    const refused = this.#refusedOnTheWay(request);
    if (refused) return refused;
    if (ticket !== this.#ssoTicket || code.trim() === EXPIRING_CODE) {
      this.#ssoTicket = null;
      return { kind: "failed", reason: "ssoExpired", message: null };
    }
    if (code.trim() !== DEMO_NGX_USERS.bob.twoFactorCode) return { kind: "failed", reason: "wrongCode", message: null };
    this.#ssoTicket = null;
    return this.#signInWithToken({ ...target, apiToken: DEMO_NGX_USERS.bob.apiToken });
  }

  async getSingleSignOnAddress(): Promise<string> {
    return "io.github.xxroxxerxx.paperlessai:/oauth/callback";
  }

  async acceptOtherUser(): Promise<SignInOutcome> {
    await this.delay();
    const held = this.#held;
    this.#held = null;
    return held?.() ?? { kind: "failed", reason: "other", message: null };
  }

  async declineOtherUser(): Promise<void> {
    await this.delay();
    this.#held = null;
  }

  readonly #declinedListeners = new Set<() => void>();

  async onOtherUserDeclined(handler: () => void): Promise<() => void> {
    this.#declinedListeners.add(handler);
    return () => this.#declinedListeners.delete(handler);
  }

  /** The sign-in of another user than the one expected, until the user decides. */
  #held: (() => SignInOutcome) | null = null;

  /** Like the backend: a sign-in to the Account `accountId` as somebody else changes nothing yet. */
  #complete(
    target: SignInTarget,
    kind: InstanceKind,
    instanceUrl: string,
    userId: number,
    displayName: string,
    apply: (entry: FakeAccount) => void,
  ): SignInOutcome {
    const { accountId } = target;
    const resolved = this.#resolveOptions(target);
    const finish = () => {
      const { entry, added } = this.#open(kind, instanceUrl, userId, displayName);
      apply(entry);
      if ("headers" in resolved) this.#storedOptions.set(entry.state.account!.id, resolved);
      return outcomeFor(entry.state.account!, added);
    };
    this.#held = null;
    const existing = this.#find(kind, instanceUrl, userId)?.state.account ?? null;
    if (accountId === undefined || existing?.id === accountId) return finish();
    this.#held = finish;
    return { kind: "otherUser", displayName, existing: existing && { ...existing } };
  }

  #find(kind: InstanceKind, instanceUrl: string, userId: number): FakeAccount | undefined {
    return this.#accounts.find(({ state: { account } }) =>
      account?.kind === kind && account.instanceUrl === instanceUrl && account.userId === String(userId));
  }

  async openRepository(): Promise<void> {
    this.state.repositoryOpened += 1;
  }

  async openIssues(): Promise<void> {
    this.state.issuesOpened += 1;
  }

  async openLogFolder(): Promise<void> {
    this.state.logFolderOpened += 1;
  }

  async updatesItself(): Promise<boolean> {
    await this.delay();
    return this.state.updatesItself;
  }

  async checkForUpdate(): Promise<AvailableUpdate | null> {
    await this.delay();
    this.state.updateChecks += 1;
    if (this.state.updateCheckFails) throw new Error("latest.json could not be read");
    return this.state.availableUpdate ? { ...this.state.availableUpdate } : null;
  }

  /** Like the backend: pauses every Account (and remembers which to resume). */
  async prepareUpdate(): Promise<void> {
    await this.delay();
    if (this.state.prepareUpdateFails) throw "uploads are still running";
    this.state.updateSteps.push("prepared");
    for (const entry of this.#accounts) {
      if (entry.state.syncPaused) continue;
      this.#resumeAfterUpdate.push(entry);
      await entry.pauseSync();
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
    this.#held = null;
    for (const listener of this.#declinedListeners) listener();
    await this.delay();
    this.state.updateSteps.push("installed");
  }

  async abandonUpdate(): Promise<void> {
    this.state.updateSteps.push("abandoned");
    for (const entry of this.#resumeAfterUpdate.splice(0)) await entry.resumeSync();
  }

  async relaunch(): Promise<void> {
    this.state.updateSteps.push("relaunched");
  }

  /** The Accounts `prepareUpdate` paused. */
  readonly #resumeAfterUpdate: FakeAccount[] = [];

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

  /** Lets every open two-factor ticket expire, like the Instance after a few minutes. */
  expireTickets(): void {
    this.#tickets.clear();
  }

  private signedIn(target: SignInTarget, user: FakeUser): SignInOutcome {
    const instanceUrl = normaliseUrl(target.url);
    const displayName = user.displayName ?? user.username;
    return this.#complete(target, "paperlessAi", instanceUrl, user.id, displayName, (entry) =>
      this.#readInstance(entry, instanceUrl));
  }

  /** What a Paperless-AI Instance says about itself after a sign-in. */
  #readInstance(entry: FakeAccount, instanceUrl: string): void {
    const check = this.state.instances[instanceUrl] ?? demoCheck(instanceUrl);
    if (check.kind === "connected" && check.instanceKind === "paperlessAi") {
      entry.state.instanceKind = "paperlessAi";
      entry.state.archiveMode = "builtin";
      entry.state.instanceVersion = check.version;
      // `switched`: the app restarts later and this Paperless-AI's session then reports that its
      // archive moved to Paperless-ngx (the start check stops Synchronization).
      if (hostOf(instanceUrl).includes("switched")) {
        entry.state.archiveMode = "paperless";
        entry.setSyncStatus("companionMode");
      }
      // `http://away.local`: the computer moves to a network where the name is not local.
      if (!check.encrypted && hostOf(instanceUrl).includes("away")) entry.setSyncStatus("httpRefused");
    }
  }

  /**
   * The Account of an accepted sign-in, now signed in and current: the one with this identity and
   * its kept state, or a new one (`added`).
   */
  #open(
    kind: InstanceKind,
    instanceUrl: string,
    userId: number,
    displayName: string,
  ): { entry: FakeAccount; added: boolean } {
    const known = this.#find(kind, instanceUrl, userId);
    const id = known?.state.account?.id ?? Math.max(this.#lastRemovedId, ...this.#accounts.map((entry) => entry.state.account?.id ?? 0)) + 1;
    const entry = this.#makeCurrent({ id, kind, instanceUrl, userId: String(userId), displayName });
    return { entry, added: !known };
  }

  #makeCurrent(account: Account): FakeAccount {
    let entry = this.#accounts.find((candidate) => candidate.state.account?.id === account.id);
    if (entry) {
      entry.credentialsChanged(true);
    } else {
      // The first Account takes over what the constructor's options described.
      entry = this.#accounts.find((candidate) => candidate.state.account === null);
      if (!entry) this.#accounts.push((entry = new FakeAccount(this.#host)));
      entry.state.signedIn = true;
    }
    entry.state.account = account;
    this.#current = entry;
    return entry;
  }

  private delay(): Promise<void> {
    if (this.state.latencyMs <= 0) return Promise.resolve();
    return new Promise((resolve) => setTimeout(resolve, this.state.latencyMs));
  }
}

function outcomeFor(account: Account, added: boolean): SignInOutcome {
  return { kind: isBroken(account) ? "unavailable" : "signedIn", account: { ...account }, added };
}

/** A host with `broken` has an Account database that cannot be opened. */
function isBroken(account: Account): boolean {
  return hostOf(account.instanceUrl).includes("broken");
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
  if (demoNgxServer(url)) {
    const providers = demoProviders(host);
    return {
      kind: "connected",
      url,
      instanceKind: "paperlessNgx",
      encrypted,
      version: null,
      passwordSignIn: true,
      singleSignOn: providers.length > 0 ? "offered" : "notOffered",
      providers,
    };
  }
  if (host.includes("badhost")) return { kind: "hostNotAllowed", host };
  if (host.includes("old")) return { kind: "versionTooOld", found: "4.8.2" };
  if (host.includes("setup")) return { kind: "archiveNotSetUp" };
  const isIp = /^[\d.]+$/.test(host) || host.startsWith("[");
  const sso = host.includes("appsso") || host.includes("ssoonly") || isIp;
  return {
    kind: "connected",
    url,
    instanceKind: "paperlessAi",
    encrypted,
    version: sso ? "4.12.0" : "4.9.0",
    passwordSignIn: !withoutPassword(host),
    singleSignOn: !sso ? "notOffered" : encrypted || isIp ? "offered" : "needsHttps",
    providers: [],
  };
}

/** The servers of the demo identity providers; the second one has another for the code. */
const DEMO_PROVIDER_HOSTS: Record<string, string[]> = {
  authentik: ["auth.example.com"],
  company: ["login.company.example", "tokens.company.example"],
};

/** The identity providers of a demo Paperless-ngx: one with `sso` in the host, two with `sso2`. */
function demoProviders(host: string): SignInProvider[] {
  if (!host.includes("sso")) return [];
  const providers = [{ id: "authentik", name: "Authentik" }];
  if (host.includes("sso2")) providers.push({ id: "company", name: "Company Login" });
  return providers;
}

/** A demo Paperless-AI without password sign-in. */
function withoutPassword(host: string): boolean {
  return host.includes("sso") && !host.includes("appsso");
}

/** How the browser returns from the single sign-on of a demo address; `null`: it does not. */
function demoBrowserAnswer(host: string, atProvider: boolean): BrowserAnswer | null {
  if (host.includes("notallowed")) return null;
  if (host.includes("cancelled")) return { kind: "failed", reason: "ssoCancelled", message: null };
  if (host.includes("denied") && atProvider) {
    return { kind: "failed", reason: "ssoProviderRefused", message: "You are not a member of the group paperless" };
  }
  if (host.includes("denied")) return { kind: "failed", reason: "ssoRefused", message: "This account is disabled" };
  if (host.includes("provider")) return { kind: "failed", reason: "ssoProviderUnreachable", message: null };
  if (host.includes("nobrowser")) return { kind: "failed", reason: "browserUnavailable", message: null };
  return { kind: "returned" };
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
    /^(127\.|10\.|192\.168\.|169\.254\.|172\.(1[6-9]|2\d|3[01])\.|100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.)/.test(host)
  );
}
