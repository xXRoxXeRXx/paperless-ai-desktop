import { describe, expect, it } from "vitest";
import { DEFAULT_PREFERENCES } from "../settings/preferences";
import { DEMO_FAILED_SYNCHRONIZATIONS, DEMO_WATCHED_FOLDERS, FakeDesktopAdapter } from "./fake-desktop-adapter";

describe("FakeDesktopAdapter scenarios", () => {
  it("fails the next call only", async () => {
    const fake = new FakeDesktopAdapter();
    fake.failNext("getPreferences", new Error("locked"));
    await expect(fake.getPreferences()).rejects.toThrow("locked");
    await expect(fake.getPreferences()).resolves.toEqual(DEFAULT_PREFERENCES);
  });

  it("fails every call and stores nothing", async () => {
    const fake = new FakeDesktopAdapter();
    fake.failAlways("setPreferences");
    await expect(fake.setPreferences({ ...DEFAULT_PREFERENCES, accent: "green" })).rejects.toThrow("setPreferences failed");
    await expect(fake.setPreferences({ ...DEFAULT_PREFERENCES, accent: "blue" })).rejects.toThrow();
    expect((await fake.getPreferences()).accent).toBe("iris");
  });

  it("answers a held call late, with what it read when it was made", async () => {
    const fake = new FakeDesktopAdapter({ instanceVersion: "4.9.2" });
    const release = fake.holdNext("getInstanceInfo");
    let answered = false;
    const reading = fake.getInstanceInfo().then((info) => {
      answered = true;
      return info;
    });
    await Promise.resolve();
    fake.storeInstanceInfo({ version: "4.10.0" });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(answered).toBe(false);

    release();

    expect((await reading).version).toBe("4.9.2");
    expect((await fake.getInstanceInfo()).version).toBe("4.10.0");
  });

  it("holds every call until released", async () => {
    const fake = new FakeDesktopAdapter({ watchedFolders: DEMO_WATCHED_FOLDERS });
    const release = fake.holdAll("listWatchedFolders");
    let answers = 0;
    const first = fake.listWatchedFolders().then(() => (answers += 1));
    const second = fake.listWatchedFolders().then(() => (answers += 1));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(answers).toBe(0);

    release();
    await Promise.all([first, second]);
    expect(answers).toBe(2);
    await expect(fake.listWatchedFolders()).resolves.toHaveLength(DEMO_WATCHED_FOLDERS.length);
  });

  it("records Activity newest first, and Failed Synchronizations", async () => {
    const fake = new FakeDesktopAdapter();
    const entry = (id: number) => ({
      id,
      occurredAt: id,
      kind: "uploaded" as const,
      folderPath: "/scans",
      relativePath: `${id}.pdf`,
      documentId: id,
      reason: null,
    });
    fake.recordActivity(entry(1));
    fake.recordActivity(entry(2));
    expect((await fake.listActivity()).map((item) => item.id)).toEqual([2, 1]);

    fake.recordFailedSynchronizations(DEMO_FAILED_SYNCHRONIZATIONS);
    fake.recordFailedSynchronizations(DEMO_FAILED_SYNCHRONIZATIONS.slice(0, 1));
    expect(await fake.listFailedSynchronizations()).toHaveLength(DEMO_FAILED_SYNCHRONIZATIONS.length);
  });

  it("moves a folder's counts and picks the folder the user chose", async () => {
    const fake = new FakeDesktopAdapter({ watchedFolders: DEMO_WATCHED_FOLDERS });
    const id = DEMO_WATCHED_FOLDERS[0].id;
    fake.setFolderCounts(id, { synchronized: 1, duplicate: 0, failed: 0, pending: 0 });
    expect((await fake.listWatchedFolders())[0].counts).toEqual({ synchronized: 1, duplicate: 0, failed: 0, pending: 0 });

    fake.setPickedFolder("/media/stick");
    await expect(fake.pickFolder("title")).resolves.toBe("/media/stick");
    fake.setPickedFolder(null);
    await expect(fake.pickFolder("title")).resolves.toBeNull();
  });

  it("cannot show a file while the file manager fails", async () => {
    const fake = new FakeDesktopAdapter({ failedSynchronizations: DEMO_FAILED_SYNCHRONIZATIONS });
    fake.setFileManagerFailure("no file manager");
    await expect(fake.revealLocalFile(101)).resolves.toEqual({ kind: "failed", message: "no file manager" });
    fake.setFileManagerFailure(null);
    await expect(fake.revealLocalFile(101)).resolves.toEqual({ kind: "shown" });
  });

  it("the fake refuses a parallelism outside 1..8", async () => {
    const fake = new FakeDesktopAdapter();
    await expect(fake.setPreferences({ ...DEFAULT_PREFERENCES, uploadParallelism: 9 })).rejects.toMatch("between 1 and 8");
    await expect(fake.setPreferences({ ...DEFAULT_PREFERENCES, uploadParallelism: 0 })).rejects.toMatch("between 1 and 8");
    expect(await fake.getPreferences()).toEqual(DEFAULT_PREFERENCES);
  });
});
