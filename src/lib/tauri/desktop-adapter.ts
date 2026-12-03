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

/**
 * The only way the frontend reaches the backend. Screens and controllers depend on this
 * interface, so they run in a plain browser (`npm run dev`) and in tests with the fake.
 */
export interface DesktopAdapter {
  /** The version of the running app, as the Rust package declares it. */
  getAppVersion(): Promise<string>;
  /** Normalises an address the user typed and checks whether the app can work with it. */
  checkInstance(url: string): Promise<InstanceCheck>;
}

/** Talks to the Rust backend through Tauri commands. */
export class TauriDesktopAdapter implements DesktopAdapter {
  getAppVersion(): Promise<string> {
    return invoke<string>("get_app_version");
  }

  checkInstance(url: string): Promise<InstanceCheck> {
    return invoke<InstanceCheck>("check_instance", { url });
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
