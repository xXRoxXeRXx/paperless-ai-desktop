import { describe, expect, it } from "vitest";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { formatBytes, formatPercent, formatRate, instanceHost, SyncStatusController } from "./sync-status-controller.svelte";

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

async function watched(fake = new FakeDesktopAdapter()) {
  const controller = new SyncStatusController(fake);
  const stop = controller.watch();
  await controller.load();
  await tick();
  return { fake, controller, stop };
}

describe("SyncStatusController", () => {
  it("is loading until the status is read, then shows it", async () => {
    const fake = new FakeDesktopAdapter({ syncStatus: "offline" });
    const controller = new SyncStatusController(fake);
    expect(controller.view).toEqual({ kind: "loading" });
    await controller.load();
    expect(controller.view).toEqual({ kind: "offline" });
  });

  it("shows n of m, the current file, the rate and the remaining count from progress events", async () => {
    const { fake, controller } = await watched();
    fake.setSyncStatus("synchronizing");
    expect(controller.view).toEqual({
      kind: "synchronizing",
      done: null,
      total: null,
      remaining: null,
      bytes: null,
      currentFile: null,
      bytesPerSecond: 0,
    });

    fake.emitSyncProgress({ currentFile: "2026/invoice.pdf", done: 3, total: 10, doneBytes: 3000, totalBytes: 10000, bytesPerSecond: 250_000 });
    expect(controller.view).toEqual({
      kind: "synchronizing",
      done: 3,
      total: 10,
      remaining: 7,
      bytes: { done: 3000, total: 10000, percent: 30 },
      currentFile: "2026/invoice.pdf",
      bytesPerSecond: 250_000,
    });

    fake.emitSyncProgress({ currentFile: null, done: 10, total: 10, doneBytes: 10000, totalBytes: 10000, bytesPerSecond: 0 });
    expect(controller.view).toMatchObject({ remaining: 0, currentFile: null });
  });

  it("measures progress in bytes, not in files", async () => {
    const { fake, controller } = await watched();
    fake.setSyncStatus("synchronizing");
    const progress = { currentFile: "big.pdf", done: 9, total: 10, bytesPerSecond: 0 };
    fake.emitSyncProgress({ ...progress, doneBytes: 999, totalBytes: 100_000 });
    expect(controller.view).toMatchObject({ bytes: { percent: 0 } });
    fake.emitSyncProgress({ ...progress, doneBytes: 99_999, totalBytes: 100_000 });
    expect(controller.view).toMatchObject({ bytes: { percent: 99 } });
    // Only empty files: nothing to measure.
    fake.emitSyncProgress({ ...progress, doneBytes: 0, totalBytes: 0 });
    expect(controller.view).toMatchObject({ bytes: null });
  });

  it("formats sizes and percentages in the user's language", () => {
    expect(formatBytes(1_250_000, "en")).toBe("1.3 MB");
    expect(formatBytes(2_500, "de")).toBe("2,5 kB");
    expect(formatPercent(42, "en")).toBe("42%");
    expect(formatPercent(42, "de")).toBe("42\u00a0%");
  });

  it("forgets the progress of a finished run", async () => {
    const { fake, controller } = await watched();
    fake.setSyncStatus("synchronizing");
    fake.emitSyncProgress({ currentFile: "a.pdf", done: 1, total: 2, doneBytes: 1000, totalBytes: 2000, bytesPerSecond: 10 });
    fake.setSyncStatus("synchronized");
    expect(controller.view).toEqual({ kind: "synchronized" });
    expect(controller.progress).toBeNull();
    fake.setSyncStatus("synchronizing");
    expect(controller.view).toMatchObject({ done: null, total: null });
  });

  it("follows offline and sign-in required", async () => {
    const { fake, controller } = await watched();
    fake.setSyncStatus("offline");
    expect(controller.view.kind).toBe("offline");
    fake.setSyncStatus("signInRequired");
    expect(controller.view.kind).toBe("signInRequired");
  });

  it("pauses and resumes", async () => {
    const { fake, controller } = await watched();
    expect(controller.paused).toBe(false);
    await controller.togglePause();
    expect(await fake.getSyncPaused()).toBe(true);
    expect(controller.view.kind).toBe("paused");
    expect(controller.paused).toBe(true);

    await controller.togglePause();
    expect(await fake.getSyncPaused()).toBe(false);
    expect(controller.view.kind).toBe("synchronized");
  });

  it("does not hide a sign-in that became necessary while pausing", async () => {
    const { fake, controller } = await watched();
    const release = fake.holdNext("pauseSync");
    const pausing = controller.togglePause();
    fake.setSyncStatus("signInRequired");
    release();
    await pausing;
    expect(await fake.getSyncPaused()).toBe(true);
    expect(controller.view.kind).toBe("signInRequired");
  });

  it("keeps the state and reports when pausing fails", async () => {
    const fake = new FakeDesktopAdapter();
    fake.failAlways("pauseSync", new Error("db locked"));
    const { controller } = await watched(fake);
    await controller.togglePause();
    expect(controller.toggleFailed).toBe(true);
    expect(controller.view.kind).toBe("synchronized");
    expect(controller.toggling).toBe(false);
  });

  it("ignores events after stopping, even when stopped before the listeners were registered", async () => {
    const { fake, controller, stop } = await watched();
    stop();
    fake.setSyncStatus("offline");
    expect(controller.view.kind).toBe("synchronized");

    const early = new SyncStatusController(fake);
    early.watch()();
    await tick();
    fake.setSyncStatus("paused");
    expect(early.status).toBeNull();
  });

  it("an event that arrives while loading wins over the older answer", async () => {
    const fake = new FakeDesktopAdapter({ syncStatus: "synchronized" });
    const controller = new SyncStatusController(fake);
    controller.watch();
    await tick();
    const release = fake.holdNext("getSyncStatus");
    const loading = controller.load();
    fake.setSyncStatus("offline");
    release();
    await loading;
    expect(controller.view.kind).toBe("offline");
  });

  it("falls back to synchronized when the status cannot be read", async () => {
    const fake = new FakeDesktopAdapter();
    fake.failAlways("getSyncStatus", new Error("no backend"));
    const controller = new SyncStatusController(fake);
    await controller.load();
    expect(controller.view.kind).toBe("synchronized");
  });
});

describe("formatRate", () => {
  it("picks a unit and formats in the user's language", () => {
    expect(formatRate(0, "en")).toBe("0 byte/s");
    expect(formatRate(512, "en")).toBe("512 byte/s");
    expect(formatRate(1_500, "en")).toBe("1.5 kB/s");
    expect(formatRate(2_345_678, "en")).toBe("2.3 MB/s");
    expect(formatRate(2_345_678, "de")).toBe("2,3 MB/s");
    expect(formatRate(45_000_000, "en")).toBe("45 MB/s");
  });
});

describe("instanceHost", () => {
  it("names the host of an Instance address", () => {
    expect(instanceHost("https://paperless.example.com")).toBe("paperless.example.com");
    expect(instanceHost("http://192.168.1.20:3000")).toBe("192.168.1.20:3000");
    expect(instanceHost("not a url")).toBe("not a url");
  });
});
