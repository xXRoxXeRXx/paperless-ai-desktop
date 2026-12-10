import { describe, expect, it } from "vitest";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { LogsController } from "./logs-controller.svelte";

describe("LogsController", () => {
  it("opens the log folder and says when it could not, until it works again", async () => {
    const fake = new FakeDesktopAdapter();
    const logs = new LogsController(fake);
    await logs.openFolder();
    expect(fake.state.logFolderOpened).toBe(1);
    expect(logs.folderFailed).toBe(false);

    const open = fake.openLogFolder.bind(fake);
    fake.openLogFolder = () => Promise.reject(new Error("no file manager"));
    await logs.openFolder();
    expect(logs.folderFailed).toBe(true);

    fake.openLogFolder = open;
    await logs.openFolder();
    expect(logs.folderFailed).toBe(false);
    expect(fake.state.logFolderOpened).toBe(2);
  });
});
