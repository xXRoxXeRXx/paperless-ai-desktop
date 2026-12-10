import type { DesktopAdapter } from "../tauri/desktop-adapter";

/** Logs → the application log files on disk. */
export class LogsController {
  folderFailed = $state(false);

  readonly #adapter: DesktopAdapter;

  constructor(adapter: DesktopAdapter) {
    this.#adapter = adapter;
  }

  /** Opens the log folder in the file manager; `folderFailed` says when that did not work. */
  async openFolder(): Promise<void> {
    this.folderFailed = false;
    try {
      await this.#adapter.openLogFolder();
    } catch {
      this.folderFailed = true;
    }
  }
}
