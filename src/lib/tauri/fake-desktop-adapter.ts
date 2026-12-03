import type {
  Account,
  CodeSignIn,
  DesktopAdapter,
  InstanceCheck,
  PasswordSignIn,
  SignInOutcome,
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

/** State the fake starts from; tests override what they need. */
export interface FakeDesktopState {
  appVersion: string;
  deviceName: string;
  /** The Account "in the keyring". */
  account: Account | null;
  users: FakeUser[];
  /** Fixed answers of `checkInstance`, by normalised address. Other addresses follow `demoCheck`. */
  instances: Record<string, InstanceCheck>;
  /** Simulated time a backend call takes, so `npm run dev` shows loading states. */
  latencyMs: number;
}

/** An in-memory backend for `npm run dev` in a browser and for tests. */
export class FakeDesktopAdapter implements DesktopAdapter {
  readonly state: FakeDesktopState;

  constructor(initial: Partial<FakeDesktopState> = {}) {
    this.state = {
      appVersion: "0.0.0-dev",
      deviceName: "Paperless-AI Desktop (fake-pc)",
      account: null,
      users: DEMO_USERS,
      instances: {},
      latencyMs: 0,
      ...initial,
    };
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

  async getAccount(): Promise<Account | null> {
    return this.state.account;
  }

  async signIn({ url, username, password, deviceName }: PasswordSignIn): Promise<SignInOutcome> {
    await this.delay();
    this.deviceNames.push(deviceName);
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

  /** Lets every open two-factor ticket expire, like the Instance after a few minutes. */
  expireTickets(): void {
    this.#tickets.clear();
  }

  private signedIn(url: string, user: FakeUser): SignInOutcome {
    const account: Account = {
      instanceUrl: normaliseUrl(url),
      userId: String(user.id),
      displayName: user.displayName ?? user.username,
    };
    this.state.account = account;
    return { kind: "signedIn", account };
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
  return withScheme.replace(/\/+$/, "");
}

/**
 * Answers for addresses without a fixed answer, so every message can be seen in a browser:
 * a host containing `companion` is in Companion Mode, `old` is too old, `setup` has no archive,
 * `missing` is not Paperless-AI, and `http://` is refused unless the host looks local.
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
  if (host.includes("old")) return { kind: "versionTooOld", found: "4.8.2" };
  if (host.includes("setup")) return { kind: "archiveNotSetUp" };
  const archiveMode = host.includes("companion") ? "paperless" : "builtin";
  return { kind: "connected", url, archiveMode, encrypted, version: "4.9.0" };
}

function looksLocal(host: string): boolean {
  return (
    host === "localhost" ||
    !host.includes(".") ||
    /\.(local|lan|home\.arpa|localhost)$/.test(host) ||
    /^(127\.|10\.|192\.168\.|169\.254\.|172\.(1[6-9]|2\d|3[01])\.)/.test(host)
  );
}
