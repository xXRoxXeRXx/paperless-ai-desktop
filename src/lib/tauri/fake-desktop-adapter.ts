import type { DesktopAdapter } from "./desktop-adapter";

/** State the fake starts from; tests override what they need. */
export interface FakeDesktopState {
  appVersion: string;
}

/** An in-memory backend for `npm run dev` in a browser and for tests. */
export class FakeDesktopAdapter implements DesktopAdapter {
  readonly state: FakeDesktopState;

  constructor(initial: Partial<FakeDesktopState> = {}) {
    this.state = { appVersion: "0.0.0-dev", ...initial };
  }

  async getAppVersion(): Promise<string> {
    return this.state.appVersion;
  }
}
