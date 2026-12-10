import type { AppPort } from "../tauri/desktop-adapter";

/** The desktop adapter ports LogsController uses. */
export type LogsControllerPorts = Pick<AppPort, "openLogFolder">;

/** Logs → the application log files on disk. */
export class LogsController {
  folderFailed = $state(false);

  readonly #adapter: LogsControllerPorts;

  constructor(adapter: LogsControllerPorts) {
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
