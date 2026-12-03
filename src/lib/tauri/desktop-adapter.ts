import { invoke } from "@tauri-apps/api/core";
import { FakeDesktopAdapter } from "./fake-desktop-adapter";

/**
 * The only way the frontend reaches the backend. Screens and controllers depend on this
 * interface, so they run in a plain browser (`npm run dev`) and in tests with the fake.
 */
export interface DesktopAdapter {
  /** The version of the running app, as the Rust package declares it. */
  getAppVersion(): Promise<string>;
}

/** Talks to the Rust backend through Tauri commands. */
export class TauriDesktopAdapter implements DesktopAdapter {
  getAppVersion(): Promise<string> {
    return invoke<string>("get_app_version");
  }
}

/** True when the page runs inside the Tauri webview rather than a plain browser. */
export function isTauriRuntime(target: object | undefined = globalThis.window): boolean {
  return target !== undefined && "__TAURI_INTERNALS__" in target;
}

/** Picks the Tauri adapter inside the app and the in-memory fake everywhere else. */
export function createDesktopAdapter(target: object | undefined = globalThis.window): DesktopAdapter {
  return isTauriRuntime(target) ? new TauriDesktopAdapter() : new FakeDesktopAdapter();
}

/** The adapter chosen once at startup. */
export const desktopAdapter: DesktopAdapter = createDesktopAdapter();
