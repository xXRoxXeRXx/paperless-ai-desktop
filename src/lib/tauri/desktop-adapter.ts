import { invoke } from "@tauri-apps/api/core";
import { FakeDesktopAdapter } from "./fake-desktop-adapter";

/** `builtin`: Built-in Archive. `paperless`: Companion Mode (Documents live in Paperless-ngx). */
export type ArchiveMode = "builtin" | "paperless";

/** The outcome of checking an Instance address (Rust `InstanceCheck`). */
export type InstanceCheck =
  | { kind: "connected"; url: string; archiveMode: ArchiveMode; encrypted: boolean; version: string }
  | { kind: "versionTooOld"; found: string }
  | { kind: "archiveNotSetUp" }
  | { kind: "httpRefused" }
  | { kind: "notFound" };

/** The signed-in Account (Rust `AccountSummary`). */
export interface Account {
  instanceUrl: string;
  /** The user's id on the Instance, as text. */
  userId: string;
  /** The display name, or the username when the Account has none. */
  displayName: string;
}

/** The Account the app starts with (Rust `AccountStatus`). */
export type AccountStatus =
  | { kind: "signedOut" }
  | { kind: "signedIn"; account: Account }
  /** Signed in, but the local Synchronization state belongs to another Account: ask to reset. */
  | { kind: "accountChanged"; account: Account };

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
  | "other";

/** The answer of one sign-in step (Rust `SignInOutcome`). */
export type SignInOutcome =
  | { kind: "signedIn"; account: Account }
  | { kind: "accountChanged"; account: Account }
  | { kind: "twoFactor"; ticket: string }
  | { kind: "failed"; reason: SignInFailure; message: string | null };

export interface PasswordSignIn {
  /** The normalised Instance address from `checkInstance`. */
  url: string;
  username: string;
  password: string;
  deviceName: string;
}

export interface CodeSignIn {
  url: string;
  /** The ticket from the `twoFactor` answer. */
  ticket: string;
  code: string;
  deviceName: string;
}

export interface ApiKeySignIn {
  url: string;
  /** A personal API Key, created in Paperless-AI under Settings → API keys. */
  apiKey: string;
}

/**
 * The only way the frontend reaches the backend. Screens and controllers depend on this
 * interface, so they run in a plain browser (`npm run dev`) and in tests with the fake.
 */
export interface DesktopAdapter {
  /** The version of the running app, as the Rust package declares it. */
  getAppVersion(): Promise<string>;
  /** Normalises an address the user typed and checks whether the app can work with it. */
  checkInstance(url: string): Promise<InstanceCheck>;
  /** `Paperless-AI Desktop (<host name>)`, at most 60 characters. */
  getDefaultDeviceName(): Promise<string>;
  /** The Account in the OS keyring and whether the local state belongs to it. */
  getAccount(): Promise<AccountStatus>;
  /** Signs in with username and password; saves the issued API Key on success. */
  signIn(request: PasswordSignIn): Promise<SignInOutcome>;
  /** The second step for Accounts with two-factor authentication. */
  signInWithCode(request: CodeSignIn): Promise<SignInOutcome>;
  /** Signs in with a pasted API Key, after checking it with an authenticated request. */
  signInWithApiKey(request: ApiKeySignIn): Promise<SignInOutcome>;
  /**
   * After `accountChanged`, the user confirmed: forget the Synchronization history of every
   * Watched Folder and bind the state to the signed-in Account.
   */
  resetSyncHistory(): Promise<Account>;
  /** Revokes the API Key (best effort, works offline) and removes it from the keyring. */
  signOut(): Promise<void>;
}

/** Talks to the Rust backend through Tauri commands. */
export class TauriDesktopAdapter implements DesktopAdapter {
  getAppVersion(): Promise<string> {
    return invoke<string>("get_app_version");
  }

  checkInstance(url: string): Promise<InstanceCheck> {
    return invoke<InstanceCheck>("check_instance", { url });
  }

  getDefaultDeviceName(): Promise<string> {
    return invoke<string>("default_device_name");
  }

  getAccount(): Promise<AccountStatus> {
    return invoke<AccountStatus>("get_account");
  }

  resetSyncHistory(): Promise<Account> {
    return invoke<Account>("reset_sync_history");
  }

  signOut(): Promise<void> {
    return invoke<void>("sign_out");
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
}

/** True when the page runs inside the Tauri webview rather than a plain browser. */
export function isTauriRuntime(target: object | undefined = globalThis.window): boolean {
  return target !== undefined && "__TAURI_INTERNALS__" in target;
}

/** Picks the Tauri adapter inside the app and the in-memory fake everywhere else. */
export function createDesktopAdapter(target: object | undefined = globalThis.window): DesktopAdapter {
  // In a browser the fake answers with a short delay, so loading states are visible.
  return isTauriRuntime(target) ? new TauriDesktopAdapter() : new FakeDesktopAdapter({ latencyMs: 400 });
}

/** The adapter chosen once at startup. */
export const desktopAdapter: DesktopAdapter = createDesktopAdapter();
