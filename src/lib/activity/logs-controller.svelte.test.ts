import { describe, expect, it, vi } from "vitest";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { LogsController } from "./logs-controller.svelte";

describe("LogsController", () => {
  it("opens the log folder and says when it could not, until it works again", async () => {
    const fake = new FakeDesktopAdapter();
    const openLogFolder = vi.spyOn(fake, "openLogFolder");
    const logs = new LogsController(fake);
    await logs.openFolder();
    expect(openLogFolder).toHaveBeenCalledOnce();
    expect(logs.folderFailed).toBe(false);

    fake.failNext("openLogFolder", new Error("no file manager"));
    await logs.openFolder();
    expect(logs.folderFailed).toBe(true);

    await logs.openFolder();
    expect(logs.folderFailed).toBe(false);
    expect(openLogFolder).toHaveBeenCalledTimes(3);
  });
});
