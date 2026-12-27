import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";
import type { SupportedLocale } from "../i18n/index";
import { demoAccounts } from "./demo-accounts";
import { FakeDesktopAdapter } from "./fake-desktop-adapter";

/**
 * `builtin`: Built-in Archive. `paperless`: the Paperless-AI keeps its Documents in Paperless-ngx;
 * the app does not synchronize with it (the user connects to that Paperless-ngx instead).
 */
export type ArchiveMode = "builtin" | "paperless";

/** The kind of Instance an Account belongs to (Rust `InstanceKind`). */
export type InstanceKind = "paperlessAi" | "paperlessNgx";

/**
 * The outcome of checking an Instance address (Rust `InstanceCheck`). `connected` is a
 * Paperless-AI Instance with the Built-in Archive (with its version) or a Paperless-ngx Instance
 * (`version: null`: Paperless-ngx names it only after sign-in).
 */
export type InstanceCheck =
  | {
      kind: "connected";
      url: string;
      instanceKind: InstanceKind;
      encrypted: boolean;
      version: string | null;
      /** Users can sign in with username and password. */
      passwordSignIn: boolean;
      singleSignOn: SingleSignOnOffer;
      /** The identity providers of a Paperless-ngx Instance, one button each; empty for Paperless-AI. */
      providers: SignInProvider[];
    }
  | { kind: "companionMode" }
  | { kind: "versionTooOld"; found: string }
  | { kind: "archiveNotSetUp" }
  | { kind: "hostNotAllowed"; host: string }
  | { kind: "httpRefused" }
  /** A reverse proxy or its sign-in page answers instead of an Instance. */
  | { kind: "proxyAnswers" }
  /** The Proxy Header at `index` (from 0) cannot be used; nothing was sent. */
  | { kind: "invalidProxyHeader"; index: number; problem: ProxyHeaderProblem }
  /** The server asks for a Client Certificate or does not accept the one presented. */
  | { kind: "clientCertificate"; problem: CertificateProblem }
  /** The app does not have the chosen Client Certificate (any more); nothing was sent. */
  | { kind: "certificateGone" }
  /** The options stored for the Account cannot be read right now; nothing was sent. */
  | { kind: "storedOptionsUnavailable" }
  | { kind: "notFound" };

/** An identity provider for single sign-on (Rust `SignInProvider`); `name` is the administrator's. */
export interface SignInProvider {
  id: string;
  name: string;
}

/**
 * Whether the app offers single sign-on (Rust `SingleSignOnOffer`). `needsHttps`: the Instance offers
 * it, but the address is a name without encryption.
 */
export type SingleSignOnOffer = "notOffered" | "needsHttps" | "offered";

/** A Proxy Header as entered; `value: null` keeps the one stored for the Account (Rust `EnteredHeader`). */
export interface EnteredProxyHeader {
  name: string;
  value: string | null;
}

/** What is wrong with a Proxy Header (Rust `HeaderProblem`). */
export type ProxyHeaderProblem = "incomplete" | "invalidName" | "reservedName" | "duplicateName" | "invalidValue";

/** Why a server does not let the Client Certificate in (Rust `CertificateProblem`). */
export type CertificateProblem = "missing" | "refused" | "expired";

/** What the window may know about a Client Certificate (Rust `CertificateInfo`). */
export interface CertificateInfo {
  subject: string;
  /** Milliseconds since 1970. */
  expiresAt: number;
}

/** Why a chosen file cannot be used as a Client Certificate (Rust `CertificateFileProblem`). */
export type CertificateFileProblem = "tooLarge" | "unreadable" | "unsupported" | "wrongPassword" | "noPrivateKey";

/** The answer to reading a certificate file; the backend keeps the certificate under `id`. */
export type ReadCertificate =
  | { kind: "read"; id: number; info: CertificateInfo }
  | { kind: "refused"; problem: CertificateFileProblem };

/** The Client Certificate to present: none, the Account's stored one, or one read on the connect screen (Rust `EnteredCertificate`). */
export type EnteredCertificate = { kind: "none" } | { kind: "stored" } | { kind: "checked"; id: number };

/** The advanced sign-in options (Rust `EnteredOptions`). */
export interface EnteredOptions {
  /** Sent with every request to the Instance. */
  proxyHeaders: EnteredProxyHeader[];
  /** Presented in every TLS handshake with the Instance. */
  clientCertificate: EnteredCertificate;
}

/** The options stored for an Account, without anything secret (Rust `StoredOptions`). */
export interface StoredOptions {
  proxyHeaderNames: string[];
  clientCertificate: CertificateInfo | null;
}

/** What a request to an Instance needs besides its address. */
export interface ConnectionOptions {
  /** The Account the user signs in to again; without it they add one. */
  accountId?: number;
  /** Missing means none. */
  options?: EnteredOptions;
}

/** An Account (Rust `AccountSummary`). */
export interface Account {
  /** The Account's id in the app; ids are never reused. */
  id: number;
  kind: InstanceKind;
  instanceUrl: string;
  /** The user's id on the Instance, as text. */
  userId: string;
  /** The display name, or the username when the Account has none. */
  displayName: string;
}

/**
 * Whether an Account can synchronize (Rust `AccountState`). `signedOut`: the keyring holds no
 * credentials for it; its Watched Folders and history stay. `unavailable`: its database cannot be
 * opened; the log says why.
 */
export type AccountState = "signedIn" | "signedOut" | "unavailable";

/** One entry of the Account list (Rust `AccountEntry`). */
export interface AccountEntry {
  account: Account;
  state: AccountState;
  /** There are credentials for it; says so also for an `unavailable` Account. */
  signedIn: boolean;
}

/** Why a sign-in step failed (Rust `SignInFailure`). */
export type SignInFailure =
  | "wrongCredentials"
  | "wrongCode"
  | "ticketExpired"
  | "passwordLoginDisabled"
  | "forbidden"
  | "rateLimited"
  | "unreachable"
  | "refused"
  | "invalidKey"
  | "notPersonalKey"
  | "keyringUnavailable"
  /** Paperless-ngx does not accept the API Token (401). */
  | "invalidToken"
  /** Paperless-ngx older than 2.16; `message` names the version found. */
  | "ngxVersionTooOld"
  /** Paperless-ngx refuses the host name; `message` names the host. */
  | "hostNotAllowed"
  /** A proxy in front of the Instance answered instead of it. */
  | "proxyRefused"
  /** The server asks for a Client Certificate, or does not accept the one presented. */
  | "clientCertificateMissing"
  | "clientCertificateRefused"
  | "clientCertificateExpired"
  /** The app does not have the chosen Client Certificate (any more); nothing was sent. */
  | "certificateGone"
  /** The options stored for the Account cannot be read right now; nothing was sent. */
  | "storedOptionsUnavailable"
  /** Single sign-on: the user cancelled in the browser. */
  | "ssoCancelled"
  /** Single sign-on: the Instance does not let the user or this app sign in; `message` says why. */
  | "ssoRefused"
  /** Single sign-on: the Instance cannot reach the identity provider. */
  | "ssoProviderUnreachable"
  /** Single sign-on: the one-time code has expired or was used. */
  | "ssoExpired"
  /** Single sign-on: the identity provider of Paperless-ngx refused; `message` is its text. */
  | "ssoProviderRefused"
  /** Single sign-on: Paperless-ngx does not take the sign-in of the identity provider. */
  | "ssoTokenRefused"
  /** Single sign-on: Paperless-ngx has no user for this sign-in. */
  | "ssoNoAccount"
  /** Single sign-on: the browser cannot be opened, or could not return to the app. */
  | "browserUnavailable"
  | "other";

/** The answer of one sign-in step (Rust `SignInOutcome`). */
export type SignInOutcome =
  /** `added`: the Account is new; otherwise its credentials were replaced. */
  | { kind: "signedIn"; account: Account; added: boolean }
  | { kind: "unavailable"; account: Account; added: boolean }
  /**
   * The user signed in to the Account `accountId` again, but as somebody else: nothing is changed
   * until `acceptOtherUser` or `declineOtherUser`. `existing`: the Account that user already has.
   */
  | { kind: "otherUser"; displayName: string; existing: Account | null }
  | { kind: "twoFactor"; ticket: string }
  /** Paperless-ngx wants the two-factor code: send it with the username and password again. */
  | { kind: "codeRequired" }
  | { kind: "failed"; reason: SignInFailure; message: string | null };

/** How waiting for the browser ended, or why it is not open yet (Rust `BrowserAnswer`). */
export type BrowserAnswer =
  /** The user has to check the servers of the identity provider; then `continueSingleSignOn`. */
  | { kind: "confirm"; hosts: string[] }
  /** The browser is back: `finishSingleSignOn` signs in. */
  | { kind: "returned" }
  /** The user stopped waiting in the app. */
  | { kind: "stopped" }
  | { kind: "failed"; reason: SignInFailure; message: string | null };

export interface SignInTarget extends ConnectionOptions {
  /** The normalised Instance address from `checkInstance`. */
  url: string;
}

export interface PasswordSignIn extends SignInTarget {
  username: string;
  password: string;
  deviceName: string;
}

export interface CodeSignIn extends SignInTarget {
  /** The ticket from the `twoFactor` answer. */
  ticket: string;
  code: string;
  deviceName: string;
}

export interface SingleSignOnRequest extends SignInTarget {
  deviceName: string;
  /** The `id` of the identity provider, for Paperless-ngx. */
  provider?: string;
}

/** The two-factor code after a single sign-on to Paperless-ngx; `ticket` from its `twoFactor` answer. */
export interface SingleSignOnCode extends SignInTarget {
  ticket: string;
  code: string;
}

export interface ApiKeySignIn extends SignInTarget {
  /** A personal API Key, created in Paperless-AI under Settings → API keys. */
  apiKey: string;
}

export interface ApiTokenSignIn extends SignInTarget {
  /** The API Auth Token from My Profile in Paperless-ngx. */
  apiToken: string;
}

export interface NgxPasswordSignIn extends SignInTarget {
  username: string;
  password: string;
  /** The two-factor code, after `codeRequired`. */
  code?: string;
}

/** A Watched Folder (Rust `WatchedFolderSummary`). */
export interface WatchedFolder {
  id: number;
  /** The canonical absolute path, in the form of the OS (`C:\Scans`, `/home/me/Scans`). */
  path: string;
  /** Glob patterns relative to the folder, as stored (normalised). */
  exclusionPatterns: string[];
  /** The name of the tag every new upload from the folder carries. */
  tag: string | null;
  /** The last upload went without the tag: the user may not view or create tags on the Instance. */
  tagRefused: boolean;
  /**
   * False while the folder cannot be reached (unplugged drive, share offline): shown as
   * "Not available". It is checked again every 30 seconds.
   */
  available: boolean;
}

/** Why Exclusion Patterns were not saved (Rust `ExclusionError`). */
export type ExclusionRefusal =
  | { kind: "notRelative"; pattern: string }
  | { kind: "negation"; pattern: string }
  | { kind: "invalidGlob"; pattern: string; message: string }
  | { kind: "folderNotFound" }
  | { kind: "database"; message: string };

export type ExclusionOutcome =
  | { kind: "saved"; patterns: string[] }
  | { kind: "refused"; refusal: ExclusionRefusal };

/** Why a tag was not accepted, before anything was saved. */
export type InvalidTag = { kind: "tagHasComma" } | { kind: "tagTooLong"; max: number };

/** Why the tag of a Watched Folder was not saved (Rust `TagError`). */
export type TagRefusal = InvalidTag | { kind: "folderNotFound" } | { kind: "database"; message: string };

export type TagOutcome = { kind: "saved"; tag: string | null } | { kind: "refused"; refusal: TagRefusal };

/** Why a folder could not be added (Rust `AddFolderError`). */
export type AddFolderRefusal =
  | { kind: "invalidPath"; path: string }
  | { kind: "notFound"; path: string }
  | { kind: "notADirectory"; path: string }
  | { kind: "unreadable"; path: string; message: string }
  | { kind: "alreadyWatched"; path: string }
  | { kind: "insideWatchedFolder"; path: string; existingPath: string }
  | { kind: "containsWatchedFolder"; path: string; existingPath: string }
  | InvalidTag
  | { kind: "database"; message: string };

export type AddFolderOutcome =
  | { kind: "added"; folder: WatchedFolder }
  | { kind: "refused"; refusal: AddFolderRefusal };

/**
 * A folder about to be added whose files another Account of the same Instance synchronizes, too
 * (Rust `SharedFolder`).
 */
export interface SharedFolder {
  /** The folder about to be added. */
  path: string;
  /** The display name of the other Account. */
  accountName: string;
  /** Its Watched Folder that is the same as, lies inside or contains `path`. */
  existingPath: string;
}

/**
 * Overall state of Synchronization. `offline`: the Instance cannot be reached and the app tries
 * again with back-off; `httpRefused`: the address is `http://` and its host is outside the user's
 * network now, so nothing is sent until it is local again; `proxyRefused`: a proxy
 * in front of the Instance answers instead of it, and the app tries again; `clientCertificate…`: the
 * server asks for a Client Certificate or does not accept the one presented, and the app tries
 * again; `signInRequired`: the Instance answered 401 and nothing runs until the user signs in again; `companionMode`: at start the signed-in Paperless-AI reported that its
 * archive is now Paperless-ngx, so nothing runs until the user signs in to that Paperless-ngx.
 */
export type SyncStatus =
  | "synchronized"
  | "synchronizing"
  | "paused"
  | "offline"
  | "httpRefused"
  | "proxyRefused"
  | "clientCertificateMissing"
  | "clientCertificateRefused"
  | "clientCertificateExpired"
  | "signInRequired"
  | "companionMode";

/** Progress of the running Synchronization (Rust `SyncProgress`, event `sync-progress`). */
export interface SyncProgress {
  /** Path of the Local File being worked on inside its Watched Folder; `null` when idle. */
  currentFile: string | null;
  /** Local Files finished in this run. */
  done: number;
  /** `done` plus the Local Files still due. */
  total: number;
  /** Bytes of the finished Local Files and what was sent of the ones being uploaded. */
  doneBytes: number;
  /** Bytes of all `total` Local Files. */
  totalBytes: number;
  bytesPerSecond: number;
}

/** A Failed Synchronization (Rust `problems::FailedSynchronization`). */
export interface FailedSynchronization {
  id: number;
  /** `null` for a Sent File. */
  watchedFolderId: number | null;
  /** The Watched Folder's path, or the directory a Sent File was sent from. */
  folderPath: string;
  /** Path inside the Watched Folder, with `/`. */
  relativePath: string;
  fileName: string;
  /** Why it failed; `null` when no reason was stored. */
  reason: FailureReason | null;
  /** Unix milliseconds. */
  failedAt: number;
}

/** A reason the app gives itself (Rust `failure::FailureCode`); the UI translates it. */
export type FailureCode =
  | "rejected"
  | "storeFailed"
  | "noOutcome"
  | "taskRevoked"
  | "consumeFailed"
  | "unreadable"
  | "missing"
  | "lookupFailed"
  | "offline"
  | "forbidden"
  | "notSupported"
  | "hostNotAllowed"
  | "versionTooOld"
  | "unexpected";

/**
 * Why a Local File failed (Rust `failure::FailureReason`): with a `code`, the app's own reason, and
 * `detail` a technical line shown as it is (an OS error, a host name); without one, `detail` is the
 * Instance's own message, shown as it is.
 */
export interface FailureReason {
  code: FailureCode | null;
  detail: string | null;
}

export type LanguageSetting = "system" | SupportedLocale;
export type ThemeSetting = "system" | "light" | "dark";
export type AccentSetting = "iris" | "blue" | "green" | "orange";

/** How the app looks and behaves (Rust `preferences::Preferences`). */
export interface Preferences {
  language: LanguageSetting;
  theme: ThemeSetting;
  accent: AccentSetting;
  /** Uploads at the same time, 1 to 8. */
  uploadParallelism: number;
  /** Start hidden in the tray when the user signs in to the computer (on by default). */
  startWithSystem: boolean;
  /** Check for updates at start and every 24 hours (on by default). */
  checkForUpdates: boolean;
}

/** A newer version announced by the GitHub Releases `latest.json`. */
export interface AvailableUpdate {
  version: string;
  /** The release notes; empty when the release has none. */
  notes: string;
  /** Publish date as RFC 3339 text, when the release names one. */
  date: string | null;
}

/** Progress of downloading an update. */
export type UpdateDownloadEvent =
  | { kind: "started"; contentLength: number | null }
  | { kind: "progress"; chunkLength: number }
  | { kind: "finished" };

/** What happened to a Local File (Rust `db::activity::ActivityKind`). */
export type ActivityKind = "uploaded" | "duplicate" | "versionUploaded" | "failed";

/** One entry of the Activity log (Rust `db::activity::ActivityEntry`). */
export interface ActivityEntry {
  id: number;
  /** Unix milliseconds. */
  occurredAt: number;
  kind: ActivityKind;
  /** The Watched Folder's path at the time. */
  folderPath: string;
  /** Path inside the Watched Folder, with `/`. */
  relativePath: string;
  /** The Document on the Instance; `null` for failures (and an answer that named no Document). */
  documentId: number | null;
  /** The Duplicate Copy Paperless-ngx kept of a Duplicate (absent in the fake's older entries). */
  duplicateCopyDocumentId?: number | null;
  /** Why it failed. */
  reason: FailureReason | null;
}

/** What the app last read about the signed-in Instance (Rust `instance_settings::InstanceInfo`). */
export interface InstanceInfo {
  /** `null` until the Instance was asked once. */
  kind: InstanceKind | null;
  /** Paperless-AI only; `null` for a Paperless-ngx Instance. */
  archiveMode: ArchiveMode | null;
  /** The Paperless-AI or Paperless-ngx version, e.g. `4.9.0`; `null` until the Instance was asked once. */
  version: string | null;
  /** Paperless-ngx: the Account setting "Tika is enabled in Paperless-ngx" (Office documents and e-mails). */
  tikaEnabled: boolean;
}

/** Why a file was not sent (Rust `sent_files::Refusal`). */
export type SendRefusal =
  | { kind: "notFound" }
  /** Only files are sent. */
  | { kind: "folder" }
  /** The Instance does not take this type of file. */
  | { kind: "unsupportedType" }
  | { kind: "hiddenOrTemporary" }
  /** `message` is the OS error. */
  | { kind: "unreadable"; message: string };

/** What became of the files the user sent (Rust `sent_files::SendReport`). */
export interface SendReport {
  /** Files waiting in the queue now. */
  queued: number;
  /** Files a Watched Folder of the Account synchronized before. */
  alreadySynchronized: number;
  refused: { path: string; reason: SendRefusal }[];
}

/** The answer of "Show in folder" (Rust `RevealError` on failure). */
export type RevealOutcome = { kind: "shown" } | { kind: "notFound" } | { kind: "failed"; message: string };

/** The running app itself. */
export interface AppPort {
  /** The version of the running app, as the Rust package declares it. */
  getAppVersion(): Promise<string>;
  /** Opens the app's source repository in the browser. */
  openRepository(): Promise<void>;
  /** Opens the app's issue tracker in the browser. */
  openIssues(): Promise<void>;
  /** Opens the folder with the app's log files in the file manager. */
  openLogFolder(): Promise<void>;
  /** The paths of the files the user sent from the file manager; each is answered only once. */
  takeFilesToSend(): Promise<string[]>;
  /** Calls `handler` when there are new files to take. Resolves to a function that stops it. */
  onFilesToSend(handler: () => void): Promise<() => void>;
}

/** Connecting to an Instance and the Account in the OS keyring. */
export interface AccountPort {
  /** Normalises an address the user typed and checks whether the app can work with it. */
  checkInstance(url: string, options?: ConnectionOptions): Promise<InstanceCheck>;
  /**
   * The advanced sign-in options stored for an Account; none while it is signed out. Rejects when
   * they cannot be read right now.
   */
  getStoredOptions(accountId: number): Promise<StoredOptions>;
  /** Lets the user choose a PKCS#12 file; `null` when they cancel. */
  pickClientCertificateFile(title: string): Promise<string | null>;
  /**
   * Reads the Client Certificate in a PKCS#12 file. Nothing is sent. `inUse` is the id of the
   * certificate the window goes on with if the user drops this file.
   */
  readClientCertificate(path: string, password: string, inUse: number | null): Promise<ReadCertificate>;
  /** Forgets the certificates read, because the user leaves the connect screen or starts afresh. */
  forgetClientCertificates(): Promise<void>;
  /** `Paperless-AI Desktop (<host name>)`, at most 60 characters. */
  getDefaultDeviceName(): Promise<string>;
  /** Every Account in the order they were added. */
  listAccounts(): Promise<AccountEntry[]>;
  /** Signs in with username and password; saves the issued API Key on success. */
  signIn(request: PasswordSignIn): Promise<SignInOutcome>;
  /** The second step for Accounts with two-factor authentication. */
  signInWithCode(request: CodeSignIn): Promise<SignInOutcome>;
  /** Signs in with a pasted API Key, after checking it with an authenticated request. */
  signInWithApiKey(request: ApiKeySignIn): Promise<SignInOutcome>;
  /**
   * Signs in to a Paperless-ngx Instance with an API Token, after checking it with an
   * authenticated request.
   */
  signInWithApiToken(request: ApiTokenSignIn): Promise<SignInOutcome>;
  /**
   * Signs in to a Paperless-ngx Instance with username and password, which fetch the user's API
   * Token. Only the token is saved. Answers `codeRequired` when the two-factor code is missing.
   */
  signInWithNgxPassword(request: NgxPasswordSignIn): Promise<SignInOutcome>;
  /**
   * Opens the single sign-on in the system browser and waits for its return to the app. With a
   * `provider` it answers `confirm` first, and the browser stays closed until `continueSingleSignOn`.
   */
  waitForSingleSignOn(request: SingleSignOnRequest): Promise<BrowserAnswer>;
  /** After `confirm`: opens the identity provider and waits for the return to the app. */
  continueSingleSignOn(): Promise<BrowserAnswer>;
  /**
   * Opens the page of the waiting single sign-on once more; false when the browser does not open.
   * True while the sign-in is still being prepared: the browser then opens by itself.
   */
  openSingleSignOnAgain(): Promise<boolean>;
  /** Stops waiting for the browser; a later return is ignored. */
  stopSingleSignOn(): Promise<void>;
  /** After `returned`: gets the API Key or API Token and saves it, as after a password sign-in. */
  finishSingleSignOn(): Promise<SignInOutcome>;
  /** After `twoFactor` from `finishSingleSignOn`: sends the code to the Paperless-ngx Instance. */
  confirmSingleSignOn(request: SingleSignOnCode): Promise<SignInOutcome>;
  /**
   * The address the browser returns to, which an administrator has to allow in Paperless-AI or at the
   * identity provider of Paperless-ngx.
   */
  getSingleSignOnAddress(): Promise<string>;
  /** After `otherUser`: adds that user as a new Account, or signs in to the one they already have. */
  acceptOtherUser(): Promise<SignInOutcome>;
  /** After `otherUser`: forgets that sign-in and revokes the API Key issued for it (best effort). */
  declineOtherUser(): Promise<void>;
  /**
   * Calls `handler` when the backend declined the user of `otherUser` on its own, because an update
   * installs. Resolves to a function that stops it.
   */
  onOtherUserDeclined(handler: () => void): Promise<() => void>;
  /**
   * Signs the Account `accountId` out: revokes its API Key (best effort, works offline) and removes
   * it from the keyring.
   */
  signOut(accountId: number): Promise<void>;
  /**
   * Signs the Account `accountId` out and forgets it with its Watched Folders and its
   * Synchronization history. Local Files and Documents stay.
   */
  removeAccount(accountId: number): Promise<void>;
  /**
   * Calls `handler` when `listAccounts` may answer something else: the keyring was locked at start
   * and can be read now, or an Account was signed out or removed. Resolves to a function
   * that stops it.
   */
  onAccountsChanged(handler: () => void): Promise<() => void>;
}

/** Watched Folders and their Exclusion Patterns. */
export interface WatchedFoldersPort {
  /** Opens the native folder picker; `null` when the user cancels. */
  pickFolder(title: string): Promise<string | null>;
  /** Every Watched Folder with the number of its Local Files per state, oldest first. */
  listWatchedFolders(): Promise<WatchedFolder[]>;
  /**
   * Adds a Watched Folder whose new uploads carry `tag` (none when empty or left out); refused when
   * it equals, lies inside or contains an existing one.
   */
  addWatchedFolder(path: string, tag?: string | null): Promise<AddFolderOutcome>;
  /**
   * Where other Accounts of the same Instance synchronize the files of `path` already: allowed, but
   * the user is asked first. Empty for a folder `addWatchedFolder` refuses.
   */
  findSharedFolders(path: string): Promise<SharedFolder[]>;
  /** `findSharedFolders` for the folders `copyWatchedFoldersFrom` would add. */
  findSharedFoldersToCopy(sourceAccountId: number): Promise<SharedFolder[]>;
  /**
   * Adds the Watched Folders of the Account `sourceAccountId` with their Exclusion Patterns and
   * tags and starts to synchronize them. The two lists are independent afterwards.
   */
  copyWatchedFoldersFrom(sourceAccountId: number): Promise<void>;
  /** Removes a Watched Folder. Files on disk and Documents on the Instance stay. */
  removeWatchedFolder(id: number): Promise<void>;
  /**
   * Calls `handler` whenever the backend changed a Watched Folder on its own (it became available
   * or not available, or moved to another drive letter) or a scan changed its Local Files. Resolves
   * to a function that stops it.
   */
  onWatchedFoldersChanged(handler: () => void): Promise<() => void>;
  /**
   * Replaces the Exclusion Patterns of a Watched Folder. Local Files that become excluded are
   * forgotten locally (their Documents stay on the Instance) and the folder is scanned again.
   */
  setExclusionPatterns(folderId: number, patterns: string[]): Promise<ExclusionOutcome>;
  /**
   * Changes the tag of a Watched Folder, or removes it (empty or `null`), and answers it as stored.
   * Only later uploads carry it.
   */
  setFolderTag(folderId: number, tag: string | null): Promise<TagOutcome>;
}

/** The state of Synchronization. */
export interface SyncPort {
  /** Whether Synchronization is paused. The pause is stored and survives a restart. */
  getSyncPaused(): Promise<boolean>;
  /** Pauses Synchronization: no new Local File starts; uploads already running finish. */
  pauseSync(): Promise<void>;
  /** Resumes Synchronization. */
  resumeSync(): Promise<void>;
  /** The overall Synchronization state. */
  getSyncStatus(): Promise<SyncStatus>;
  /** Calls `handler` with each new overall state. Resolves to a function that stops it. */
  onSyncStatusChanged(handler: (status: SyncStatus) => void): Promise<() => void>;
  /** Calls `handler` with the progress of the running Synchronization. Resolves to a stop function. */
  onSyncProgress(handler: (progress: SyncProgress) => void): Promise<() => void>;
}

/** What the app knows about the signed-in Instance. */
export interface InstancePort {
  /** Archive mode and Paperless-AI version of the signed-in Instance, as last read. */
  getInstanceInfo(): Promise<InstanceInfo>;
  /** Stores "Tika is enabled in Paperless-ngx"; the backend then scans every Watched Folder again. */
  setTikaEnabled(enabled: boolean): Promise<void>;
}

/** Finding and installing a newer version of the app. */
export interface UpdatesPort {
  /** Whether the app updates itself. The Microsoft Store updates its own copy. */
  updatesItself(): Promise<boolean>;
  /** Asks GitHub Releases for a newer version; `null` when this one is the latest. */
  checkForUpdate(): Promise<AvailableUpdate | null>;
  /**
   * Pauses Synchronization for the update and waits until running uploads finish (rejects after
   * five minutes). Remembers whether it ran, so the restarted app resumes it.
   */
  prepareUpdate(): Promise<void>;
  /**
   * Downloads and installs the update found by the last `checkForUpdate`. Once it is downloaded, the
   * backend declines an open `otherUser`, since the install may end the app.
   */
  installUpdate(onEvent: (event: UpdateDownloadEvent) => void): Promise<void>;
  /** The update did not install: resumes Synchronization if `prepareUpdate` paused it. */
  abandonUpdate(): Promise<void>;
  /** Restarts the app (into the installed update). */
  relaunch(): Promise<void>;
}

/** The Activity log and the Documents it links to. */
export interface ActivityPort {
  /** The Activity log, newest first (at most 500 entries). */
  listActivity(): Promise<ActivityEntry[]>;
  /** Opens Document `id` of the signed-in Instance in the browser (Paperless-ngx: its details page). */
  openDocument(documentId: number): Promise<void>;
}

/** Failed Synchronizations. */
export interface ProblemsPort {
  /** Every Failed Synchronization, most recent first. */
  listFailedSynchronizations(): Promise<FailedSynchronization[]>;
  /** Puts the given Failed Synchronizations (all without `ids`) back in the queue; returns how many. */
  retryFailedSynchronizations(ids?: number[]): Promise<number>;
  /** Shows the Local File in Explorer / Finder / the file manager (its folder when the file is gone). */
  revealLocalFile(id: number): Promise<RevealOutcome>;
  /** Forgets a failed Sent File, so it is not listed any more. The file on disk stays. */
  forgetSentFile(id: number): Promise<void>;
}

/** Sending files without a Watched Folder. */
export interface SendPort {
  /** Queues the files at `paths` for this Account, once each. */
  sendFiles(paths: string[]): Promise<SendReport>;
}

/** How the app looks and behaves. */
export interface PreferencesPort {
  /** The stored language, theme, accent and upload parallelism. */
  getPreferences(): Promise<Preferences>;
  /** Stores them; the backend applies its part (tray locale, parallelism) at once. */
  setPreferences(preferences: Preferences): Promise<Preferences>;
}

/** What belongs to one Account. Ids of folders and files are unique only within it. */
export type AccountPorts = WatchedFoldersPort & SyncPort & InstancePort & ActivityPort & ProblemsPort & SendPort;

/**
 * The only way the frontend reaches the backend: every port, as the Tauri and the fake adapter
 * each implement them. The ports of one Account come from `forAccount`, so a call that was started
 * for an Account can never reach another one. A controller takes only the ports it uses, so it runs in a plain browser
 * (`npm run dev`) and in tests with the fake.
 */
export type DesktopAdapter = AppPort &
  AccountPort &
  UpdatesPort &
  PreferencesPort & {
    /** The ports of the Account `accountId`. */
    forAccount(accountId: number): AccountPorts;
  };

/** Talks to the Rust backend through Tauri commands. */
export class TauriDesktopAdapter implements DesktopAdapter {
  getAppVersion(): Promise<string> {
    return invoke<string>("get_app_version");
  }

  checkInstance(url: string, options: ConnectionOptions = {}): Promise<InstanceCheck> {
    return invoke<InstanceCheck>("check_instance", { url, ...options });
  }

  getStoredOptions(accountId: number): Promise<StoredOptions> {
    return invoke<StoredOptions>("get_stored_options", { accountId });
  }

  async pickClientCertificateFile(title: string): Promise<string | null> {
    const filters = [{ name: "PKCS#12", extensions: ["p12", "pfx"] }];
    const selected = await open({ directory: false, multiple: false, title, filters });
    return typeof selected === "string" ? selected : null;
  }

  readClientCertificate(path: string, password: string, inUse: number | null): Promise<ReadCertificate> {
    return invoke<ReadCertificate>("read_client_certificate", { path, password, inUse });
  }

  forgetClientCertificates(): Promise<void> {
    return invoke<void>("forget_client_certificates");
  }

  getDefaultDeviceName(): Promise<string> {
    return invoke<string>("default_device_name");
  }

  listAccounts(): Promise<AccountEntry[]> {
    return invoke<AccountEntry[]>("list_accounts");
  }

  signOut(accountId: number): Promise<void> {
    return invoke<void>("sign_out", { accountId });
  }

  removeAccount(accountId: number): Promise<void> {
    return invoke<void>("remove_account", { accountId });
  }

  onAccountsChanged(handler: () => void): Promise<() => void> {
    return listen("accounts-changed", () => handler());
  }

  forAccount(accountId: number): AccountPorts {
    return new TauriAccountPorts(accountId);
  }

  signIn(request: PasswordSignIn): Promise<SignInOutcome> {
    return invoke<SignInOutcome>("sign_in", { ...request });
  }

  signInWithCode(request: CodeSignIn): Promise<SignInOutcome> {
    return invoke<SignInOutcome>("sign_in_with_code", { ...request });
  }

  signInWithApiKey(request: ApiKeySignIn): Promise<SignInOutcome> {
    return invoke<SignInOutcome>("sign_in_with_api_key", { ...request });
  }

  signInWithApiToken(request: ApiTokenSignIn): Promise<SignInOutcome> {
    return invoke<SignInOutcome>("sign_in_with_api_token", { ...request });
  }

  signInWithNgxPassword(request: NgxPasswordSignIn): Promise<SignInOutcome> {
    return invoke<SignInOutcome>("sign_in_with_ngx_password", { ...request });
  }

  waitForSingleSignOn(request: SingleSignOnRequest): Promise<BrowserAnswer> {
    return invoke<BrowserAnswer>("wait_for_single_sign_on", { ...request });
  }

  continueSingleSignOn(): Promise<BrowserAnswer> {
    return invoke<BrowserAnswer>("continue_single_sign_on");
  }

  openSingleSignOnAgain(): Promise<boolean> {
    return invoke<boolean>("open_single_sign_on_again");
  }

  stopSingleSignOn(): Promise<void> {
    return invoke<void>("stop_single_sign_on");
  }

  finishSingleSignOn(): Promise<SignInOutcome> {
    return invoke<SignInOutcome>("finish_single_sign_on");
  }

  confirmSingleSignOn(request: SingleSignOnCode): Promise<SignInOutcome> {
    return invoke<SignInOutcome>("confirm_single_sign_on", { ...request });
  }

  getSingleSignOnAddress(): Promise<string> {
    return invoke<string>("get_single_sign_on_address");
  }

  acceptOtherUser(): Promise<SignInOutcome> {
    return invoke<SignInOutcome>("accept_other_user");
  }

  declineOtherUser(): Promise<void> {
    return invoke<void>("decline_other_user");
  }

  onOtherUserDeclined(handler: () => void): Promise<() => void> {
    return listen("other-user-declined", () => handler());
  }

  openRepository(): Promise<void> {
    return invoke<void>("open_repository");
  }

  openIssues(): Promise<void> {
    return invoke<void>("open_issues");
  }

  openLogFolder(): Promise<void> {
    return invoke<void>("open_log_folder");
  }

  takeFilesToSend(): Promise<string[]> {
    return invoke<string[]>("take_files_to_send");
  }

  onFilesToSend(handler: () => void): Promise<() => void> {
    return listen("files-to-send", () => handler());
  }

  updatesItself(): Promise<boolean> {
    return invoke<boolean>("updates_itself");
  }

  async checkForUpdate(): Promise<AvailableUpdate | null> {
    const update = await check();
    // Only the latest answer is kept; its Rust resource is released when it is replaced.
    void this.#pendingUpdate?.close();
    this.#pendingUpdate = update;
    if (!update) return null;
    return { version: update.version, notes: update.body?.trim() ?? "", date: update.date ?? null };
  }

  prepareUpdate(): Promise<void> {
    return invoke<void>("prepare_update");
  }

  async installUpdate(onEvent: (event: UpdateDownloadEvent) => void): Promise<void> {
    const update = this.#pendingUpdate;
    if (!update) throw new Error("no update to install: check for updates first");
    await update.download((event) => {
      if (event.event === "Started") onEvent({ kind: "started", contentLength: event.data.contentLength ?? null });
      else if (event.event === "Progress") onEvent({ kind: "progress", chunkLength: event.data.chunkLength });
      else onEvent({ kind: "finished" });
    });
    await invoke<void>("before_update_install");
    await update.install();
  }

  abandonUpdate(): Promise<void> {
    return invoke<void>("abandon_update");
  }

  relaunch(): Promise<void> {
    return relaunch();
  }

  #pendingUpdate: Update | null = null;

  getPreferences(): Promise<Preferences> {
    return invoke<Preferences>("get_preferences");
  }

  setPreferences(preferences: Preferences): Promise<Preferences> {
    return invoke<Preferences>("set_preferences", { preferences });
  }
}

/**
 * The commands of one Account; each names it. The backend sends the events of every Account, with
 * its id; only those of this Account reach the handlers.
 */
class TauriAccountPorts implements AccountPorts {
  readonly #accountId: number;

  constructor(accountId: number) {
    this.#accountId = accountId;
  }

  #listen<Payload = object>(event: string, handler: (payload: Payload) => void): Promise<() => void> {
    return listen<Payload & { accountId: number }>(event, ({ payload }) => {
      if (payload.accountId === this.#accountId) handler(payload);
    });
  }

  async pickFolder(title: string): Promise<string | null> {
    const selected = await open({ directory: true, multiple: false, title });
    return typeof selected === "string" ? selected : null;
  }

  listWatchedFolders(): Promise<WatchedFolder[]> {
    return invoke<WatchedFolder[]>("list_watched_folders", { accountId: this.#accountId });
  }

  async addWatchedFolder(path: string, tag: string | null = null): Promise<AddFolderOutcome> {
    try {
      return { kind: "added", folder: await invoke<WatchedFolder>("add_watched_folder", { accountId: this.#accountId, path, tag }) };
    } catch (error) {
      // The command rejects with the serialized `AddFolderError`; anything else is unexpected.
      if (hasKind(error)) return { kind: "refused", refusal: error as AddFolderRefusal };
      throw error;
    }
  }

  findSharedFolders(path: string): Promise<SharedFolder[]> {
    return invoke<SharedFolder[]>("find_shared_folders", { accountId: this.#accountId, path });
  }

  findSharedFoldersToCopy(sourceAccountId: number): Promise<SharedFolder[]> {
    return invoke<SharedFolder[]>("find_shared_folders_to_copy", { accountId: this.#accountId, sourceAccountId });
  }

  copyWatchedFoldersFrom(sourceAccountId: number): Promise<void> {
    return invoke<void>("copy_watched_folders", { accountId: this.#accountId, sourceAccountId });
  }

  async removeWatchedFolder(id: number): Promise<void> {
    await invoke<boolean>("remove_watched_folder", { accountId: this.#accountId, id });
  }

  onWatchedFoldersChanged(handler: () => void): Promise<() => void> {
    return this.#listen("watched-folders-changed", () => handler());
  }

  async setExclusionPatterns(folderId: number, patterns: string[]): Promise<ExclusionOutcome> {
    try {
      return { kind: "saved", patterns: await invoke<string[]>("set_exclusion_patterns", { accountId: this.#accountId, folderId, patterns }) };
    } catch (error) {
      if (hasKind(error)) return { kind: "refused", refusal: error as ExclusionRefusal };
      throw error;
    }
  }

  async setFolderTag(folderId: number, tag: string | null): Promise<TagOutcome> {
    try {
      return { kind: "saved", tag: await invoke<string | null>("set_folder_tag", { accountId: this.#accountId, folderId, tag }) };
    } catch (error) {
      if (hasKind(error)) return { kind: "refused", refusal: error as TagRefusal };
      throw error;
    }
  }

  getSyncPaused(): Promise<boolean> {
    return invoke<boolean>("get_sync_paused", { accountId: this.#accountId });
  }

  pauseSync(): Promise<void> {
    return invoke<void>("pause_sync", { accountId: this.#accountId });
  }

  resumeSync(): Promise<void> {
    return invoke<void>("resume_sync", { accountId: this.#accountId });
  }

  getSyncStatus(): Promise<SyncStatus> {
    return invoke<SyncStatus>("get_sync_status", { accountId: this.#accountId });
  }

  onSyncStatusChanged(handler: (status: SyncStatus) => void): Promise<() => void> {
    return this.#listen<{ status: SyncStatus }>("sync-status", ({ status }) => handler(status));
  }

  onSyncProgress(handler: (progress: SyncProgress) => void): Promise<() => void> {
    return this.#listen<{ progress: SyncProgress }>("sync-progress", ({ progress }) => handler(progress));
  }

  getInstanceInfo(): Promise<InstanceInfo> {
    return invoke<InstanceInfo>("get_instance_info", { accountId: this.#accountId });
  }

  setTikaEnabled(enabled: boolean): Promise<void> {
    return invoke<void>("set_tika_enabled", { accountId: this.#accountId, enabled });
  }

  listFailedSynchronizations(): Promise<FailedSynchronization[]> {
    return invoke<FailedSynchronization[]>("list_failed_synchronizations", { accountId: this.#accountId });
  }

  retryFailedSynchronizations(ids?: number[]): Promise<number> {
    return invoke<number>("retry_failed_synchronizations", { accountId: this.#accountId, ids: ids ?? null });
  }

  async revealLocalFile(id: number): Promise<RevealOutcome> {
    try {
      await invoke<void>("reveal_local_file", { accountId: this.#accountId, id });
      return { kind: "shown" };
    } catch (error) {
      if (hasKind(error) && error.kind === "notFound") return { kind: "notFound" };
      const message = hasKind(error) ? String((error as { message?: unknown }).message ?? "") : String(error);
      return { kind: "failed", message };
    }
  }

  forgetSentFile(id: number): Promise<void> {
    return invoke<void>("forget_sent_file", { accountId: this.#accountId, id });
  }

  sendFiles(paths: string[]): Promise<SendReport> {
    return invoke<SendReport>("send_files", { accountId: this.#accountId, paths });
  }

  listActivity(): Promise<ActivityEntry[]> {
    return invoke<ActivityEntry[]>("list_activity", { accountId: this.#accountId });
  }

  openDocument(documentId: number): Promise<void> {
    return invoke<void>("open_document", { accountId: this.#accountId, documentId });
  }
}

/** A serialized Rust error enum: an object with a `kind`. */
function hasKind(value: unknown): value is { kind: string } {
  return typeof value === "object" && value !== null && typeof (value as { kind?: unknown }).kind === "string";
}

/** True when the page runs inside the Tauri webview rather than a plain browser. */
export function isTauriRuntime(target: object | undefined = globalThis.window): boolean {
  return target !== undefined && "__TAURI_INTERNALS__" in target;
}

/** Picks the Tauri adapter inside the app and the in-memory fake everywhere else. */
export function createDesktopAdapter(target: object | undefined = globalThis.window): DesktopAdapter {
  // In a browser the fake answers with a short delay, so loading states are visible.
  if (isTauriRuntime(target)) return new TauriDesktopAdapter();
  const fake = new FakeDesktopAdapter({
    latencyMs: 400,
    browserReturnMs: 4000,
    accounts: demoAccounts(globalThis.location?.search),
    // `?store` plays the copy from the Microsoft Store.
    updatesItself: !new URLSearchParams(globalThis.location?.search).has("store"),
  });
  // Lets the browser console (and UI checks) play backend events, e.g.
  // `__desktopFake.setSyncStatus("offline")` or `__desktopFake.forAccount(2).emitSyncProgress({...})`.
  if (target) (target as { __desktopFake?: FakeDesktopAdapter }).__desktopFake = fake;
  return fake;
}

/** The adapter chosen once at startup. */
export const desktopAdapter: DesktopAdapter = createDesktopAdapter();
