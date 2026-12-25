import { describe, expect, it, vi } from "vitest";
import { DEFAULT_PREFERENCES } from "../settings/preferences";
import { DEMO_ACCOUNTS, demoAccounts } from "./demo-accounts";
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

describe("FakeDesktopAdapter with several Accounts", () => {
  const demo = () => new FakeDesktopAdapter({ accounts: DEMO_ACCOUNTS });

  it("starts with both kinds, one with Failed Synchronizations, one paused and one signed out", async () => {
    const fake = demo();
    const ids = DEMO_ACCOUNTS.map((entry) => entry.account!.id);
    const failed = await Promise.all(ids.map(async (id) => (await fake.forAccount(id).listFailedSynchronizations()).length));
    const paused = await Promise.all(ids.map((id) => fake.forAccount(id).getSyncPaused()));
    expect(new Set(DEMO_ACCOUNTS.map((entry) => entry.account!.kind))).toEqual(new Set(["paperlessAi", "paperlessNgx"]));
    expect(failed).toEqual([2, 0, 0, 0]);
    expect(paused).toEqual([false, false, true, false]);
    expect(DEMO_ACCOUNTS.map((entry) => entry.signedIn)).toEqual([true, true, true, false]);
    expect((await fake.listAccounts()).map((entry) => entry.state)).toEqual(["signedIn", "signedIn", "signedIn", "signedOut"]);
  });

  it("selects the demo Accounts from the page's query", async () => {
    expect(demoAccounts("")).toHaveLength(4);
    expect(demoAccounts("?accounts=one")).toEqual(DEMO_ACCOUNTS.slice(0, 1));
    const none = new FakeDesktopAdapter({ accounts: demoAccounts("?accounts=none") });
    await expect(none.listAccounts()).resolves.toEqual([]);
  });

  it("keeps the state and the events of the Accounts apart", async () => {
    const fake = demo();
    const [first, second] = [vi.fn(), vi.fn()];
    await fake.forAccount(1).onSyncStatusChanged(first);
    await fake.forAccount(2).onSyncStatusChanged(second);
    fake.forAccount(2).setSyncStatus("offline");
    await fake.forAccount(1).removeWatchedFolder(1);
    expect(first).not.toHaveBeenCalled();
    expect(second.mock.calls).toEqual([["offline"]]);
    await expect(fake.forAccount(1).getSyncStatus()).resolves.toBe("synchronized");
    await expect(fake.forAccount(2).listWatchedFolders()).resolves.toHaveLength(1);
  });

  it("refuses every command for an unknown Account and for one whose database cannot be opened", async () => {
    const fake = demo();
    await expect(fake.forAccount(99).listWatchedFolders()).rejects.toBe("there is no usable Account 99");
    await expect(fake.forAccount(99).pauseSync()).rejects.toBe("there is no usable Account 99");
    const broken = await fake.signInWithApiKey({ url: "https://broken.example", apiKey: "pai_demo_anna" });
    if (broken.kind !== "unavailable") throw new Error("the database opened");
    await expect(fake.forAccount(broken.account.id).getSyncStatus()).rejects.toMatch("no usable Account");
  });

  it("keeps an Account and its state across a sign-out and signing in again", async () => {
    const fake = demo();
    await fake.signOut(1);
    expect((await fake.listAccounts())[0]).toMatchObject({ account: { id: 1 }, state: "signedOut" });
    await fake.signInWithApiKey({ url: "https://paperless.example.com", apiKey: "pai_demo_anna" });
    expect(await fake.listAccounts()).toHaveLength(4);
    expect((await fake.listAccounts())[0]).toMatchObject({ account: { id: 1, name: "Private" }, state: "signedIn" });
    await expect(fake.listWatchedFolders()).resolves.toHaveLength(DEMO_WATCHED_FOLDERS.length);
  });

  it("forgets a removed Account; the same user is a new one afterwards", async () => {
    const fake = demo();
    for (const id of [1, 2, 3, 4]) await fake.removeAccount(id);
    await expect(fake.listAccounts()).resolves.toEqual([]);
    await expect(fake.forAccount(1).listWatchedFolders()).rejects.toMatch("no usable Account");
    const again = await fake.signInWithApiKey({ url: "https://paperless.example.com", apiKey: "pai_demo_anna" });
    expect(again).toMatchObject({ kind: "signedIn", added: true, account: { id: 5, name: "Anna" } });
    await expect(fake.forAccount(5).listWatchedFolders()).resolves.toEqual([]);
  });

  it("adds a new Account with nothing in it", async () => {
    const fake = demo();
    const added = await fake.signInWithApiKey({ url: "https://new.example", apiKey: "pai_demo_anna" });
    expect(added).toMatchObject({ kind: "signedIn", account: { id: 5 } });
    await expect(fake.forAccount(5).listWatchedFolders()).resolves.toEqual([]);
  });

  it("renames an Account; an empty name becomes the display name", async () => {
    const fake = demo();
    const changed = vi.fn();
    await fake.onAccountsChanged(changed);
    await expect(fake.renameAccount(1, " Home ")).resolves.toMatchObject({ name: "Home" });
    expect(changed).toHaveBeenCalledOnce();
    await expect(fake.renameAccount(1, " ")).resolves.toMatchObject({ name: "Anna" });
    expect((await fake.listAccounts())[0].account.name).toBe("Anna");
    await expect(fake.renameAccount(99, "Home")).rejects.toMatch("no Account 99");
  });

  it("copies Watched Folders with their Exclusion Patterns into an independent list", async () => {
    const fake = demo();
    const added = await fake.signInWithApiKey({ url: "https://new.example", apiKey: "pai_demo_anna" });
    expect(added).toMatchObject({ added: true });
    await fake.forAccount(1).setExclusionPatterns(1, ["*.draft.pdf"]);
    await fake.forAccount(1).setFolderTag(1, "Private");
    await fake.forAccount(5).copyWatchedFoldersFrom(1);
    await fake.forAccount(5).copyWatchedFoldersFrom(1);
    const list = async (id: number) =>
      (await fake.forAccount(id).listWatchedFolders()).map(({ path, exclusionPatterns, tag }) => ({ path, exclusionPatterns, tag }));
    const source = await list(1);
    expect(source[0]).toMatchObject({ exclusionPatterns: ["*.draft.pdf"], tag: "Private" });
    expect(await list(5)).toEqual(source);

    await fake.forAccount(5).removeWatchedFolder(1);
    expect(await list(1)).toEqual(source);
    await expect(fake.forAccount(5).copyWatchedFoldersFrom(99)).rejects.toMatch("no usable Account 99");
  });

  it("finds folders another Account of the same Instance watches", async () => {
    const fake = demo();
    await fake.signInWithApiKey({ url: "https://paperless.example.com", apiKey: "pai_demo_bob" });
    const bob = fake.forAccount(5);
    const existingPath = "/home/anna/Documents/Paperless";
    for (const path of [existingPath, `${existingPath}/2026`, "/home/anna"]) {
      await expect(bob.findSharedFolders(path)).resolves.toEqual([{ path, accountName: "Private", existingPath }]);
    }
    await expect(bob.findSharedFolders("/home/anna/Scans")).resolves.toEqual([]);
    await expect(bob.findSharedFoldersToCopy(1)).resolves.toHaveLength(2);
    await expect(bob.findSharedFoldersToCopy(3)).resolves.toEqual([]);
    // Refused within the Account, and allowed on another Instance.
    await expect(fake.forAccount(1).findSharedFolders(existingPath)).resolves.toEqual([]);
    await expect(fake.forAccount(2).findSharedFolders(existingPath)).resolves.toEqual([]);

    await bob.copyWatchedFoldersFrom(1);
    await expect(bob.findSharedFoldersToCopy(1)).resolves.toEqual([]);
  });

  it("resumes after an update only the Accounts that were running", async () => {
    const fake = demo();
    const paused = () => Promise.all([1, 2, 3].map((id) => fake.forAccount(id).getSyncPaused()));
    await fake.prepareUpdate();
    expect(await paused()).toEqual([true, true, true]);
    await fake.abandonUpdate();
    expect(await paused()).toEqual([false, false, true]);
  });

  it("fails a method for whichever Account calls it", async () => {
    const fake = demo();
    fake.failNext("pauseSync");
    await expect(fake.forAccount(2).pauseSync()).rejects.toThrow("pauseSync failed");
    await expect(fake.forAccount(2).pauseSync()).resolves.toBeUndefined();
  });
});
