import type { DesktopAdapter, InstanceCheck } from "./desktop-adapter";

/** State the fake starts from; tests override what they need. */
export interface FakeDesktopState {
  appVersion: string;
  /** Fixed answers of `checkInstance`, by normalised address. Other addresses follow `demoCheck`. */
  instances: Record<string, InstanceCheck>;
  /** Simulated time a backend call takes, so `npm run dev` shows loading states. */
  latencyMs: number;
}

/** An in-memory backend for `npm run dev` in a browser and for tests. */
export class FakeDesktopAdapter implements DesktopAdapter {
  readonly state: FakeDesktopState;

  constructor(initial: Partial<FakeDesktopState> = {}) {
    this.state = { appVersion: "0.0.0-dev", instances: {}, latencyMs: 0, ...initial };
  }

  async getAppVersion(): Promise<string> {
    return this.state.appVersion;
  }

  async checkInstance(input: string): Promise<InstanceCheck> {
    await this.delay();
    const url = normaliseUrl(input);
    return this.state.instances[url] ?? demoCheck(url);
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
