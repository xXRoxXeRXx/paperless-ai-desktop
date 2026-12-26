import { beforeEach, describe, expect, it, vi } from "vitest";

const tauri = vi.hoisted(() => ({ invoke: vi.fn(), open: vi.fn(), listen: vi.fn(), check: vi.fn(), relaunch: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: tauri.open }));
vi.mock("@tauri-apps/plugin-updater", () => ({ check: tauri.check }));
vi.mock("@tauri-apps/plugin-process", () => ({ relaunch: tauri.relaunch }));

import { TauriDesktopAdapter, createDesktopAdapter, isTauriRuntime, type EnteredOptions } from "./desktop-adapter";
import {
  DEMO_ACTIVITY,
  DEMO_WATCHED_FOLDERS,
  EXPIRING_CODE,
  FAKE_PASSWORD,
  FakeDesktopAdapter,
  demoCheck,
  demoNgxServer,
  normaliseUrl,
} from "./fake-desktop-adapter";

describe("FakeDesktopAdapter", () => {
  it("returns a development version by default", async () => {
    await expect(new FakeDesktopAdapter().getAppVersion()).resolves.toBe("0.0.0-dev");
  });

  it("returns the version it was given", async () => {
    await expect(new FakeDesktopAdapter({ appVersion: "1.2.3" }).getAppVersion()).resolves.toBe("1.2.3");
  });

  it("answers checkInstance from fixed answers by normalised address", async () => {
    const fake = new FakeDesktopAdapter({ instances: { "https://nas.example": { kind: "archiveNotSetUp" } } });
    await expect(fake.checkInstance(" nas.example/ ")).resolves.toEqual({ kind: "archiveNotSetUp" });
  });

  it("normalises like the Rust side", () => {
    expect(normaliseUrl("  paperless.example.com/ ")).toBe("https://paperless.example.com");
    expect(normaliseUrl("http://nas:8080//")).toBe("http://nas:8080");
    expect(normaliseUrl("https://host/paperless/")).toBe("https://host/paperless");
    expect(normaliseUrl("HTTP://NAS.local")).toBe("http://nas.local");
    expect(normaliseUrl("https://Paperless.Example:443/Archive/")).toBe("https://paperless.example/Archive");
    expect(normaliseUrl("http://host:443")).toBe("http://host:443");
  });

  it("signs in demo users, with a code for bob", async () => {
    const fake = new FakeDesktopAdapter();
    const base = { url: "paperless.example.com/", deviceName: "pc" };
    await expect(fake.signIn({ ...base, username: "anna", password: "nope" })).resolves.toMatchObject({
      kind: "failed", reason: "wrongCredentials",
    });
    const step = await fake.signIn({ ...base, username: "bob", password: FAKE_PASSWORD });
    expect(step.kind).toBe("twoFactor");
    const ticket = step.kind === "twoFactor" ? step.ticket : "";
    await expect(fake.signInWithCode({ ...base, ticket, code: EXPIRING_CODE })).resolves.toMatchObject({
      reason: "ticketExpired",
    });
    await expect(fake.listAccounts()).resolves.toEqual([]);
    await expect(fake.signIn({ ...base, username: "anna", password: FAKE_PASSWORD })).resolves.toEqual({
      kind: "signedIn", account: { id: 1, kind: "paperlessAi", instanceUrl: "https://paperless.example.com", userId: "1", displayName: "Anna", name: "Anna" },
      added: true,
    });
    await expect(fake.listAccounts()).resolves.toMatchObject([{ state: "signedIn", account: { displayName: "Anna" } }]);

    await fake.signOut();
    await expect(fake.listAccounts()).resolves.toMatchObject([{ state: "signedOut" }]);
    const other = await fake.signInWithApiKey({ url: base.url, apiKey: "pai_demo_bob" });
    expect(other.kind).toBe("signedIn");
    await expect(fake.listAccounts()).resolves.toMatchObject([
      { state: "signedOut", account: { userId: "1" } },
      { state: "signedIn", account: { userId: "2" } },
    ]);
  });

  it("answers unavailable for an Account whose database cannot be opened", async () => {
    const fake = new FakeDesktopAdapter();
    const outcome = await fake.signInWithApiKey({ url: "https://broken.example", apiKey: "pai_demo_anna" });
    expect(outcome).toMatchObject({ kind: "unavailable", account: { userId: "1" } });
    await expect(fake.listAccounts()).resolves.toMatchObject([{ state: "unavailable", account: { userId: "1" } }]);
  });

  it("names the Paperless-ngx server behind each demo address", () => {
    expect(demoNgxServer("https://ngx2.example")).toEqual({ version: "2.16.3", apiVersion: 9 });
    expect(demoNgxServer("https://ngx3.example")).toEqual({ version: "3.5.1", apiVersion: 10 });
    expect(demoNgxServer("https://ngxold.example")).toEqual({ version: "2.15.3", apiVersion: 8 });
    expect(demoNgxServer("https://paperless.example")).toBeNull();
  });

  it("has demo addresses for single sign-on", () => {
    const ways = (url: string) => {
      const check = demoCheck(url);
      return check.kind === "connected" ? [check.passwordSignIn, check.singleSignOn] : null;
    };
    expect(ways("https://sso.example.com")).toEqual([false, "notOffered"]);
    expect(ways("https://appsso.example.com")).toEqual([true, "offered"]);
    expect(ways("https://ssoonly.example.com")).toEqual([false, "offered"]);
    expect(ways("http://appsso.local")).toEqual([true, "needsHttps"]);
    expect(ways("http://192.168.1.5:3000")).toEqual([true, "offered"]);
    expect(ways("https://ngx-sso.example.com")).toEqual([true, "offered"]);
    expect(ways("https://ngx.example.com")).toEqual([true, "notOffered"]);
  });

  it("has a demo answer for every outcome", () => {
    expect(demoCheck("https://paperless.example.com")).toEqual({
      kind: "connected", url: "https://paperless.example.com", instanceKind: "paperlessAi", encrypted: true, version: "4.9.0", passwordSignIn: true, singleSignOn: "notOffered", providers: [],
    });
    expect(demoCheck("http://192.168.1.5:3000")).toMatchObject({ kind: "connected", encrypted: false });
    expect(demoCheck("http://100.101.102.103:3000")).toMatchObject({ kind: "connected", encrypted: false });
    expect(demoCheck("http://100.128.0.0")).toEqual({ kind: "httpRefused" });
    for (const host of ["ngx2.example", "ngx3.example", "ngxold.example"]) {
      expect(demoCheck(`https://${host}`)).toEqual({
        kind: "connected", url: `https://${host}`, instanceKind: "paperlessNgx", encrypted: true, version: null, passwordSignIn: true, singleSignOn: "notOffered", providers: [],
      });
    }
    expect(demoCheck("http://ngx.local:8000")).toMatchObject({ instanceKind: "paperlessNgx", encrypted: false });
    expect(demoCheck("https://badhost.example")).toEqual({ kind: "hostNotAllowed", host: "badhost.example" });
    expect(demoCheck("https://old.example")).toEqual({ kind: "versionTooOld", found: "4.8.2" });
    expect(demoCheck("https://setup.example")).toEqual({ kind: "archiveNotSetUp" });
    expect(demoCheck("http://paperless.example.com")).toEqual({ kind: "httpRefused" });
    expect(demoCheck("https://missing.example")).toEqual({ kind: "notFound" });
    expect(demoCheck("https://")).toEqual({ kind: "notFound" });
  });
});

describe("FakeDesktopAdapter Watched Folders", () => {
  it("adds, refuses overlaps like the Rust side, and removes", async () => {
    const fake = new FakeDesktopAdapter();
    await expect(fake.listWatchedFolders()).resolves.toEqual([]);
    const added = await fake.addWatchedFolder("/home/anna/Scans/");
    expect(added).toEqual({
      kind: "added",
      folder: { id: 1, path: "/home/anna/Scans", exclusionPatterns: [], tag: null, tagRefused: false, counts: { pending: 0, synchronized: 0, duplicate: 0, failed: 0 }, available: true },
    });
    await expect(fake.addWatchedFolder("/home/anna/Scans")).resolves.toMatchObject({
      refusal: { kind: "alreadyWatched" },
    });
    await expect(fake.addWatchedFolder("/home/anna/Scans/2026")).resolves.toMatchObject({
      refusal: { kind: "insideWatchedFolder", existingPath: "/home/anna/Scans" },
    });
    await expect(fake.addWatchedFolder("/home")).resolves.toMatchObject({
      refusal: { kind: "containsWatchedFolder", existingPath: "/home/anna/Scans" },
    });
    await expect(fake.addWatchedFolder("/home/anna/Scans-2026")).resolves.toMatchObject({ kind: "added" });
    await expect(fake.addWatchedFolder("/home/anna/scans")).resolves.toMatchObject({ kind: "added" });
    await fake.removeWatchedFolder(1);
    expect((await fake.listWatchedFolders()).map((folder) => folder.id)).toEqual([2, 3]);
  });

  it("compares Windows-style paths without case and with either separator", async () => {
    const fake = new FakeDesktopAdapter();
    await fake.addWatchedFolder("C:\\Users\\Anna\\Scans");
    await expect(fake.addWatchedFolder("c:/users/anna/scans/2026")).resolves.toMatchObject({
      refusal: { kind: "insideWatchedFolder" },
    });
  });

  it("pauses and resumes Synchronization", async () => {
    const fake = new FakeDesktopAdapter();
    await expect(fake.getSyncPaused()).resolves.toBe(false);
    await fake.pauseSync();
    await expect(fake.getSyncPaused()).resolves.toBe(true);
    await fake.resumeSync();
    await expect(fake.getSyncPaused()).resolves.toBe(false);
    await expect(new FakeDesktopAdapter({ syncPaused: true }).getSyncPaused()).resolves.toBe(true);
  });

  it("reports sync status changes once to listeners", async () => {
    const fake = new FakeDesktopAdapter();
    const handler = vi.fn();
    const stop = await fake.onSyncStatusChanged(handler);
    await expect(fake.getSyncStatus()).resolves.toBe("synchronized");
    fake.setSyncStatus("offline");
    fake.setSyncStatus("offline");
    await fake.pauseSync();
    expect(handler.mock.calls).toEqual([["offline"], ["paused"]]);
    stop();
    await fake.resumeSync();
    expect(handler).toHaveBeenCalledTimes(2);
    await expect(fake.getSyncStatus()).resolves.toBe("synchronized");
  });

  it("learns the archive mode at sign-in", async () => {
    const builtin = new FakeDesktopAdapter();
    await builtin.signIn({ url: "paperless.example.com", username: "anna", password: FAKE_PASSWORD, deviceName: "pc" });
    await expect(builtin.getInstanceInfo()).resolves.toMatchObject({ archiveMode: "builtin" });
    await expect(builtin.getSyncStatus()).resolves.toBe("synchronized");
  });

  it("has a demo Paperless-AI whose archive moves to Paperless-ngx after the sign-in", async () => {
    const fake = new FakeDesktopAdapter();
    const handler = vi.fn();
    await fake.onSyncStatusChanged(handler);
    await fake.signIn({ url: "switched.example", username: "anna", password: FAKE_PASSWORD, deviceName: "pc" });
    await expect(fake.getInstanceInfo()).resolves.toMatchObject({ archiveMode: "paperless" });
    await expect(fake.getSyncStatus()).resolves.toBe("companionMode");
    expect(handler).toHaveBeenCalledWith("companionMode");
  });

  it("has a demo http:// address that is outside the home network after the sign-in", async () => {
    const fake = new FakeDesktopAdapter();
    await fake.signIn({ url: "http://away.local", username: "anna", password: FAKE_PASSWORD, deviceName: "pc" });
    await expect(fake.getSyncStatus()).resolves.toBe("httpRefused");
  });

  it("normalises and refuses Exclusion Patterns like the Rust side", async () => {
    const fake = new FakeDesktopAdapter();
    const { folder } = (await fake.addWatchedFolder("/scans")) as { folder: { id: number } };
    await expect(
      fake.setExclusionPatterns(folder.id, [" **/tmp/** ", "", "./Archive\\2020/", "*.draft.pdf", "*.DRAFT.pdf"]),
    ).resolves.toEqual({ kind: "saved", patterns: ["**/tmp/**", "Archive/2020", "*.draft.pdf"] });
    for (const [pattern, kind] of [["/etc/*", "notRelative"], ["C:/x", "notRelative"], ["../x", "notRelative"],
      ["!x", "negation"], ["[a", "invalidGlob"], ["{a,b", "invalidGlob"]]) {
      await expect(fake.setExclusionPatterns(folder.id, [pattern])).resolves.toMatchObject({ refusal: { kind } });
    }
    expect((await fake.listWatchedFolders())[0].exclusionPatterns).toEqual(["**/tmp/**", "Archive/2020", "*.draft.pdf"]);
    await expect(fake.setExclusionPatterns(99, [])).resolves.toEqual({
      kind: "refused", refusal: { kind: "folderNotFound" },
    });
  });

  it("does not change the shared demo folders", async () => {
    const fake = new FakeDesktopAdapter({ watchedFolders: DEMO_WATCHED_FOLDERS });
    await fake.removeWatchedFolder(DEMO_WATCHED_FOLDERS[0].id);
    expect(DEMO_WATCHED_FOLDERS).toHaveLength(2);
  });

  it("forgets a removed folder's Failed Synchronizations and keeps its Activity", async () => {
    const failed = (id: number, watchedFolderId: number, folderPath: string) => ({
      id, watchedFolderId, folderPath, relativePath: "a.pdf", fileName: "a.pdf", reason: null, failedAt: 1,
    });
    const activity = {
      id: 1, occurredAt: 1, kind: "failed" as const, folderPath: DEMO_WATCHED_FOLDERS[0].path,
      relativePath: "a.pdf", documentId: null, reason: null,
    };
    const [removed, kept] = DEMO_WATCHED_FOLDERS;
    const fake = new FakeDesktopAdapter({
      watchedFolders: DEMO_WATCHED_FOLDERS,
      failedSynchronizations: [failed(1, removed.id, removed.path), failed(2, kept.id, kept.path)],
      activity: [activity],
    });
    await fake.removeWatchedFolder(removed.id);
    expect((await fake.listFailedSynchronizations()).map((item) => item.id)).toEqual([2]);
    await expect(fake.listActivity()).resolves.toEqual([activity]);
  });

  it("shows a demo folder that is not available", () => {
    expect(DEMO_WATCHED_FOLDERS.map((folder) => folder.available)).toEqual([true, false]);
  });

  it("tells listeners when a folder's availability changes", async () => {
    const fake = new FakeDesktopAdapter({ watchedFolders: DEMO_WATCHED_FOLDERS });
    const handler = vi.fn();
    const stop = await fake.onWatchedFoldersChanged(handler);
    fake.setFolderAvailable(2, false);
    expect(handler).not.toHaveBeenCalled();
    fake.setFolderAvailable(2, true);
    expect(handler).toHaveBeenCalledOnce();
    await expect(fake.listWatchedFolders()).resolves.toMatchObject([{ available: true }, { available: true }]);
    stop();
    fake.setFolderAvailable(2, false);
    expect(handler).toHaveBeenCalledOnce();
  });
});

describe("TauriDesktopAdapter", () => {
  beforeEach(() => {
    tauri.invoke.mockReset();
    tauri.open.mockReset();
    tauri.listen.mockReset();
  });

  it("listens for the backend's watched-folders-changed event", async () => {
    const adapter = new TauriDesktopAdapter().forAccount(4);
    const unlisten = vi.fn();
    tauri.listen.mockResolvedValue(unlisten);
    const handler = vi.fn();
    await expect(adapter.onWatchedFoldersChanged(handler)).resolves.toBe(unlisten);
    expect(tauri.listen).toHaveBeenCalledWith("watched-folders-changed", expect.any(Function));
    const send = tauri.listen.mock.calls[0][1];
    send({ event: "watched-folders-changed", id: 1, payload: { accountId: 5 } });
    expect(handler, "another Account's event").not.toHaveBeenCalled();
    send({ event: "watched-folders-changed", id: 1, payload: { accountId: 4 } });
    expect(handler).toHaveBeenCalledOnce();
  });

  it("listens for the backend's accounts-changed event", async () => {
    tauri.listen.mockResolvedValue(vi.fn());
    const handler = vi.fn();
    await new TauriDesktopAdapter().onAccountsChanged(handler);
    expect(tauri.listen).toHaveBeenCalledWith("accounts-changed", expect.any(Function));
    tauri.listen.mock.calls[0][1]({ event: "accounts-changed", id: 1, payload: null });
    expect(handler).toHaveBeenCalledOnce();
  });

  it("takes the files the user sent and queues them for one Account", async () => {
    tauri.listen.mockResolvedValue(vi.fn());
    const handler = vi.fn();
    const adapter = new TauriDesktopAdapter();
    await adapter.onFilesToSend(handler);
    expect(tauri.listen).toHaveBeenCalledWith("files-to-send", expect.any(Function));
    tauri.listen.mock.calls[0][1]({ event: "files-to-send", id: 1, payload: null });
    expect(handler).toHaveBeenCalledOnce();

    tauri.invoke.mockResolvedValue(["C:\\a.pdf"]);
    await expect(adapter.takeFilesToSend()).resolves.toEqual(["C:\\a.pdf"]);
    expect(tauri.invoke).toHaveBeenCalledWith("take_files_to_send");

    const report = { queued: 1, alreadySynchronized: 0, refused: [] };
    tauri.invoke.mockResolvedValue(report);
    await expect(adapter.forAccount(4).sendFiles(["C:\\a.pdf"])).resolves.toEqual(report);
    expect(tauri.invoke).toHaveBeenCalledWith("send_files", { accountId: 4, paths: ["C:\\a.pdf"] });

    tauri.invoke.mockResolvedValue(undefined);
    await adapter.forAccount(4).forgetSentFile(9);
    expect(tauri.invoke).toHaveBeenCalledWith("forget_sent_file", { accountId: 4, id: 9 });
  });

  it("listens for the backend's other-user-declined event", async () => {
    tauri.listen.mockResolvedValue(vi.fn());
    const handler = vi.fn();
    await new TauriDesktopAdapter().onOtherUserDeclined(handler);
    expect(tauri.listen).toHaveBeenCalledWith("other-user-declined", expect.any(Function));
    tauri.listen.mock.calls[0][1]({ event: "other-user-declined", id: 1, payload: null });
    expect(handler).toHaveBeenCalledOnce();
  });

  it("reads the sync status and listens for the sync-status event", async () => {
    const adapter = new TauriDesktopAdapter().forAccount(4);
    tauri.invoke.mockResolvedValue("offline");
    await expect(adapter.getSyncStatus()).resolves.toBe("offline");
    expect(tauri.invoke).toHaveBeenCalledWith("get_sync_status", { accountId: 4 });

    const unlisten = vi.fn();
    tauri.listen.mockResolvedValue(unlisten);
    const handler = vi.fn();
    await expect(adapter.onSyncStatusChanged(handler)).resolves.toBe(unlisten);
    expect(tauri.listen).toHaveBeenCalledWith("sync-status", expect.any(Function));
    const send = tauri.listen.mock.calls[0][1];
    send({ event: "sync-status", id: 1, payload: { accountId: 5, status: "offline" } });
    send({ event: "sync-status", id: 1, payload: { accountId: 4, status: "signInRequired" } });
    expect(handler.mock.calls).toEqual([["signInRequired"]]);
  });

  it("listens for sync-progress", async () => {
    const adapter = new TauriDesktopAdapter().forAccount(4);
    tauri.listen.mockResolvedValue(vi.fn());
    const handler = vi.fn();
    await adapter.onSyncProgress(handler);
    expect(tauri.listen).toHaveBeenCalledWith("sync-progress", expect.any(Function));
    const progress = { currentFile: "a.pdf", done: 1, total: 3, bytesPerSecond: 10 };
    const send = tauri.listen.mock.calls.at(-1)![1];
    send({ event: "sync-progress", id: 2, payload: { accountId: 5, progress: { ...progress, done: 2 } } });
    send({ event: "sync-progress", id: 2, payload: { accountId: 4, progress } });
    expect(handler.mock.calls).toEqual([[progress]]);
  });

  it("checks, installs and restarts through the updater and process plugins", async () => {
    const adapter = new TauriDesktopAdapter();
    tauri.check.mockResolvedValueOnce(null);
    await expect(adapter.checkForUpdate()).resolves.toBeNull();
    await expect(adapter.installUpdate(() => {})).rejects.toThrow("check for updates first");

    const close = vi.fn().mockResolvedValue(undefined);
    const steps: string[] = [];
    const download = vi.fn(async (onEvent: (event: unknown) => void) => {
      onEvent({ event: "Started", data: { contentLength: 10 } });
      onEvent({ event: "Progress", data: { chunkLength: 10 } });
      onEvent({ event: "Finished" });
      steps.push("download");
    });
    const install = vi.fn(async () => void steps.push("install"));
    tauri.invoke.mockImplementation(async (command: string) => void steps.push(command));
    tauri.check.mockResolvedValueOnce({ version: "0.2.0", body: " Notes \n", date: undefined, download, install, close });
    await expect(adapter.checkForUpdate()).resolves.toEqual({ version: "0.2.0", notes: "Notes", date: null });

    const events: unknown[] = [];
    await adapter.installUpdate((event) => events.push(event));
    expect(events).toEqual([{ kind: "started", contentLength: 10 }, { kind: "progress", chunkLength: 10 }, { kind: "finished" }]);
    expect(steps).toEqual(["download", "before_update_install", "install"]);

    tauri.check.mockResolvedValueOnce(null);
    await adapter.checkForUpdate();
    expect(close, "the previous answer is released").toHaveBeenCalledOnce();

    tauri.invoke.mockResolvedValue(undefined);
    await adapter.prepareUpdate();
    expect(tauri.invoke).toHaveBeenCalledWith("prepare_update");
    await adapter.abandonUpdate();
    expect(tauri.invoke).toHaveBeenCalledWith("abandon_update");
    await adapter.relaunch();
    expect(tauri.relaunch).toHaveBeenCalledOnce();
  });

  it("reads the Instance info and opens the repository through commands", async () => {
    const adapter = new TauriDesktopAdapter();
    tauri.invoke.mockResolvedValue({ archiveMode: "paperless", version: "4.9.0" });
    await expect(adapter.forAccount(4).getInstanceInfo()).resolves.toEqual({ archiveMode: "paperless", version: "4.9.0" });
    expect(tauri.invoke).toHaveBeenCalledWith("get_instance_info", { accountId: 4 });

    tauri.invoke.mockResolvedValue(undefined);
    await adapter.openRepository();
    expect(tauri.invoke).toHaveBeenCalledWith("open_repository");

    await adapter.openIssues();
    expect(tauri.invoke).toHaveBeenCalledWith("open_issues");

    await adapter.forAccount(4).setTikaEnabled(true);
    expect(tauri.invoke).toHaveBeenCalledWith("set_tika_enabled", { accountId: 4, enabled: true });
  });

  it("fake takes archive mode and version from the Instance at sign-in", async () => {
    const fake = new FakeDesktopAdapter();
    await expect(fake.getInstanceInfo()).resolves.toEqual({ kind: null, archiveMode: null, version: null, tikaEnabled: false });
    await fake.signIn({ url: "https://paperless.example", username: "anna", password: "correct horse", deviceName: "PC" });
    await expect(fake.getInstanceInfo()).resolves.toEqual({
      kind: "paperlessAi", archiveMode: "builtin", version: "4.9.0", tikaEnabled: false,
    });
  });

  it("fake signs in to the demo Paperless-ngx servers with an API Token", async () => {
    const fake = new FakeDesktopAdapter();
    await expect(fake.signInWithApiToken({ url: "https://ngx3.example", apiToken: "wrong" })).resolves.toEqual({
      kind: "failed", reason: "invalidToken", message: null,
    });
    await expect(fake.signInWithApiToken({ url: "https://ngxold.example", apiToken: "ngx_demo_anna" })).resolves.toEqual({
      kind: "failed", reason: "ngxVersionTooOld", message: "2.15.3",
    });
    await expect(fake.signInWithApiToken({ url: "https://badhost.example", apiToken: "ngx_demo_anna" })).resolves.toEqual({
      kind: "failed", reason: "hostNotAllowed", message: "badhost.example",
    });
    await expect(fake.listAccounts()).resolves.toEqual([]);

    await expect(fake.signInWithApiToken({ url: "ngx2.example/", apiToken: " ngx_demo_anna " })).resolves.toEqual({
      kind: "signedIn",
      account: { id: 1, kind: "paperlessNgx", instanceUrl: "https://ngx2.example", userId: "3", displayName: "Anna Muster", name: "Anna Muster" },
      added: true,
    });
    await expect(fake.getInstanceInfo()).resolves.toEqual({
      kind: "paperlessNgx", archiveMode: null, version: "2.16.3", tikaEnabled: false,
    });
    await expect(fake.listAccounts()).resolves.toMatchObject([{ state: "signedIn", account: { kind: "paperlessNgx", userId: "3" } }]);
  });

  it("lists, retries and reveals Failed Synchronizations through commands", async () => {
    const adapter = new TauriDesktopAdapter().forAccount(4);
    tauri.invoke.mockResolvedValue([]);
    await expect(adapter.listFailedSynchronizations()).resolves.toEqual([]);
    expect(tauri.invoke).toHaveBeenCalledWith("list_failed_synchronizations", { accountId: 4 });

    tauri.invoke.mockResolvedValue(2);
    await expect(adapter.retryFailedSynchronizations()).resolves.toBe(2);
    expect(tauri.invoke).toHaveBeenCalledWith("retry_failed_synchronizations", { accountId: 4, ids: null });
    await adapter.retryFailedSynchronizations([7]);
    expect(tauri.invoke).toHaveBeenCalledWith("retry_failed_synchronizations", { accountId: 4, ids: [7] });

    tauri.invoke.mockResolvedValue(undefined);
    await expect(adapter.revealLocalFile(7)).resolves.toEqual({ kind: "shown" });
    expect(tauri.invoke).toHaveBeenCalledWith("reveal_local_file", { accountId: 4, id: 7 });
    tauri.invoke.mockRejectedValue({ kind: "notFound" });
    await expect(adapter.revealLocalFile(7)).resolves.toEqual({ kind: "notFound" });
    tauri.invoke.mockRejectedValue({ kind: "failed", message: "no file manager" });
    await expect(adapter.revealLocalFile(7)).resolves.toEqual({ kind: "failed", message: "no file manager" });
  });

  it("reads and stores the preferences through commands", async () => {
    const adapter = new TauriDesktopAdapter();
    const preferences = { language: "de", theme: "dark", accent: "green", uploadParallelism: 5, startWithSystem: true, checkForUpdates: true } as const;
    tauri.invoke.mockResolvedValue(preferences);
    await expect(adapter.getPreferences()).resolves.toEqual(preferences);
    expect(tauri.invoke).toHaveBeenCalledWith("get_preferences");
    await expect(adapter.setPreferences(preferences)).resolves.toEqual(preferences);
    expect(tauri.invoke).toHaveBeenCalledWith("set_preferences", { preferences });
  });

  it("lists the Activity log and opens a Document through commands", async () => {
    const adapter = new TauriDesktopAdapter().forAccount(4);
    tauri.invoke.mockResolvedValue([]);
    await expect(adapter.listActivity()).resolves.toEqual([]);
    expect(tauri.invoke).toHaveBeenCalledWith("list_activity", { accountId: 4 });

    tauri.invoke.mockResolvedValue(undefined);
    await adapter.openDocument(42);
    expect(tauri.invoke).toHaveBeenCalledWith("open_document", { accountId: 4, documentId: 42 });
  });

  it("opens the native folder picker for one folder", async () => {
    const adapter = new TauriDesktopAdapter().forAccount(4);
    tauri.open.mockResolvedValue("C:\\Scans");
    await expect(adapter.pickFolder("Choose")).resolves.toBe("C:\\Scans");
    expect(tauri.open).toHaveBeenCalledWith({ directory: true, multiple: false, title: "Choose" });
    tauri.open.mockResolvedValue(null);
    await expect(adapter.pickFolder("Choose")).resolves.toBeNull();
  });

  it("manages Watched Folders through their commands", async () => {
    const adapter = new TauriDesktopAdapter().forAccount(4);
    const folder = { id: 3, path: "/scans", exclusionPatterns: [], tag: null, tagRefused: false, counts: { pending: 1, synchronized: 0, duplicate: 0, failed: 0 }, available: true };
    tauri.invoke.mockResolvedValue([folder]);
    await expect(adapter.listWatchedFolders()).resolves.toEqual([folder]);
    expect(tauri.invoke).toHaveBeenCalledWith("list_watched_folders", { accountId: 4 });

    tauri.invoke.mockResolvedValue(folder);
    await expect(adapter.addWatchedFolder("/scans")).resolves.toEqual({ kind: "added", folder });
    expect(tauri.invoke).toHaveBeenCalledWith("add_watched_folder", { accountId: 4, path: "/scans", tag: null });
    await adapter.addWatchedFolder("/scans", "Scan");
    expect(tauri.invoke).toHaveBeenCalledWith("add_watched_folder", { accountId: 4, path: "/scans", tag: "Scan" });

    const refusal = { kind: "containsWatchedFolder", path: "/", existingPath: "/scans" };
    tauri.invoke.mockRejectedValue(refusal);
    await expect(adapter.addWatchedFolder("/")).resolves.toEqual({ kind: "refused", refusal });
    tauri.invoke.mockRejectedValue("ipc broke");
    await expect(adapter.addWatchedFolder("/")).rejects.toBe("ipc broke");

    tauri.invoke.mockResolvedValue(true);
    const shared = [{ path: "/scans", accountName: "Private", existingPath: "/" }];
    tauri.invoke.mockResolvedValue(shared);
    await expect(adapter.findSharedFolders("/scans")).resolves.toEqual(shared);
    expect(tauri.invoke).toHaveBeenCalledWith("find_shared_folders", { accountId: 4, path: "/scans" });
    await expect(adapter.findSharedFoldersToCopy(9)).resolves.toEqual(shared);
    expect(tauri.invoke).toHaveBeenCalledWith("find_shared_folders_to_copy", { accountId: 4, sourceAccountId: 9 });
    await adapter.copyWatchedFoldersFrom(9);
    expect(tauri.invoke).toHaveBeenCalledWith("copy_watched_folders", { accountId: 4, sourceAccountId: 9 });
    await adapter.removeWatchedFolder(3);
    expect(tauri.invoke).toHaveBeenCalledWith("remove_watched_folder", { accountId: 4, id: 3 });

    tauri.invoke.mockResolvedValue(["**/tmp/**"]);
    await expect(adapter.setExclusionPatterns(3, [" **/tmp/** "])).resolves.toEqual({
      kind: "saved", patterns: ["**/tmp/**"],
    });
    expect(tauri.invoke).toHaveBeenCalledWith("set_exclusion_patterns", { accountId: 4, folderId: 3, patterns: [" **/tmp/** "] });
    tauri.invoke.mockRejectedValue({ kind: "negation", pattern: "!x" });
    await expect(adapter.setExclusionPatterns(3, ["!x"])).resolves.toEqual({
      kind: "refused", refusal: { kind: "negation", pattern: "!x" },
    });

    tauri.invoke.mockResolvedValue("Scan");
    await expect(adapter.setFolderTag(3, " Scan ")).resolves.toEqual({ kind: "saved", tag: "Scan" });
    expect(tauri.invoke).toHaveBeenCalledWith("set_folder_tag", { accountId: 4, folderId: 3, tag: " Scan " });
    tauri.invoke.mockRejectedValue({ kind: "tagHasComma" });
    await expect(adapter.setFolderTag(3, "a,b")).resolves.toEqual({ kind: "refused", refusal: { kind: "tagHasComma" } });
    tauri.invoke.mockRejectedValue("ipc broke");
    await expect(adapter.setFolderTag(3, "a")).rejects.toBe("ipc broke");

    tauri.invoke.mockResolvedValue(true);
    await expect(adapter.getSyncPaused()).resolves.toBe(true);
    expect(tauri.invoke).toHaveBeenCalledWith("get_sync_paused", { accountId: 4 });
    tauri.invoke.mockResolvedValue(undefined);
    await adapter.pauseSync();
    expect(tauri.invoke).toHaveBeenCalledWith("pause_sync", { accountId: 4 });
    await adapter.resumeSync();
    expect(tauri.invoke).toHaveBeenCalledWith("resume_sync", { accountId: 4 });
  });

  it("reads the version through the get_app_version command", async () => {
    tauri.invoke.mockResolvedValue("0.1.0");
    await expect(new TauriDesktopAdapter().getAppVersion()).resolves.toBe("0.1.0");
    expect(tauri.invoke).toHaveBeenCalledWith("get_app_version");
  });

  it("checks an address through the check_instance command", async () => {
    tauri.invoke.mockResolvedValue({ kind: "notFound" });
    await expect(new TauriDesktopAdapter().checkInstance("nas.local")).resolves.toEqual({ kind: "notFound" });
    expect(tauri.invoke).toHaveBeenCalledWith("check_instance", { url: "nas.local" });
    const options: EnteredOptions = {
      proxyHeaders: [{ name: "X-Proxy-Auth", value: null }],
      clientCertificate: { kind: "stored" },
    };
    const adapter = new TauriDesktopAdapter();
    await adapter.checkInstance("nas.local", { accountId: 4, options });
    expect(tauri.invoke).toHaveBeenCalledWith("check_instance", { url: "nas.local", accountId: 4, options });
    await adapter.getStoredOptions(4);
    expect(tauri.invoke).toHaveBeenCalledWith("get_stored_options", { accountId: 4 });
  });

  it("reads a client certificate from the file the user picks", async () => {
    const adapter = new TauriDesktopAdapter();
    tauri.open.mockResolvedValueOnce("C:\\laptop.p12").mockResolvedValueOnce(null);
    await expect(adapter.pickClientCertificateFile("Choose")).resolves.toBe("C:\\laptop.p12");
    expect(tauri.open).toHaveBeenCalledWith(
      expect.objectContaining({ title: "Choose", directory: false, filters: [{ name: "PKCS#12", extensions: ["p12", "pfx"] }] }),
    );
    await expect(adapter.pickClientCertificateFile("Choose")).resolves.toBeNull();
    await adapter.readClientCertificate("C:\\laptop.p12", "secret", 3);
    expect(tauri.invoke).toHaveBeenCalledWith("read_client_certificate", { path: "C:\\laptop.p12", password: "secret", inUse: 3 });
    await adapter.forgetClientCertificates();
    expect(tauri.invoke).toHaveBeenLastCalledWith("forget_client_certificates");
  });

  it("signs in through the sign_in and sign_in_with_code commands", async () => {
    const adapter = new TauriDesktopAdapter();
    tauri.invoke.mockResolvedValue({ kind: "twoFactor", ticket: "t-1" });
    await adapter.signIn({ url: "https://x", username: "anna", password: "pw", deviceName: "pc" });
    expect(tauri.invoke).toHaveBeenCalledWith("sign_in", {
      url: "https://x", username: "anna", password: "pw", deviceName: "pc",
    });
    await adapter.signInWithCode({ url: "https://x", ticket: "t-1", code: "123456", deviceName: "pc" });
    expect(tauri.invoke).toHaveBeenCalledWith("sign_in_with_code", {
      url: "https://x", ticket: "t-1", code: "123456", deviceName: "pc",
    });
  });

  it("signs in with single sign-on through its commands", async () => {
    const adapter = new TauriDesktopAdapter();
    tauri.invoke.mockResolvedValue({ kind: "returned" });
    const request = { url: "https://x", accountId: 2, deviceName: "pc" };
    await expect(adapter.waitForSingleSignOn(request)).resolves.toEqual({ kind: "returned" });
    expect(tauri.invoke).toHaveBeenLastCalledWith("wait_for_single_sign_on", request);
    await adapter.finishSingleSignOn();
    expect(tauri.invoke).toHaveBeenLastCalledWith("finish_single_sign_on");
    await adapter.openSingleSignOnAgain();
    expect(tauri.invoke).toHaveBeenLastCalledWith("open_single_sign_on_again");
    await adapter.stopSingleSignOn();
    expect(tauri.invoke).toHaveBeenLastCalledWith("stop_single_sign_on");
    await adapter.getSingleSignOnAddress();
    expect(tauri.invoke).toHaveBeenLastCalledWith("get_single_sign_on_address");
  });

  it("signs in with an API key through the sign_in_with_api_key command", async () => {
    tauri.invoke.mockResolvedValue({ kind: "failed", reason: "invalidKey", message: null });
    await new TauriDesktopAdapter().signInWithApiKey({ url: "https://x", apiKey: "pai_k" });
    await new TauriDesktopAdapter().signInWithApiToken({ url: "https://x", apiToken: "tok" });
    expect(tauri.invoke).toHaveBeenCalledWith("sign_in_with_api_token", { url: "https://x", apiToken: "tok" });
    expect(tauri.invoke).toHaveBeenCalledWith("sign_in_with_api_key", { url: "https://x", apiKey: "pai_k" });
    const password = { url: "https://x", username: "anna", password: "pw", code: "123456" };
    await new TauriDesktopAdapter().signInWithNgxPassword(password);
    expect(tauri.invoke).toHaveBeenCalledWith("sign_in_with_ngx_password", password);
  });

  it("names the Account of a repeated sign-in and answers the question about another user", async () => {
    const adapter = new TauriDesktopAdapter();
    tauri.invoke.mockResolvedValue({ kind: "otherUser", displayName: "bob", existing: null });
    await adapter.signInWithApiKey({ url: "https://x", accountId: 4, apiKey: "pai_k" });
    expect(tauri.invoke).toHaveBeenCalledWith("sign_in_with_api_key", { url: "https://x", accountId: 4, apiKey: "pai_k" });
    await adapter.acceptOtherUser();
    expect(tauri.invoke).toHaveBeenLastCalledWith("accept_other_user");
    await adapter.declineOtherUser();
    expect(tauri.invoke).toHaveBeenLastCalledWith("decline_other_user");
  });

  it("renames an Account", async () => {
    tauri.invoke.mockResolvedValue({ id: 4, name: "Private" });
    await expect(new TauriDesktopAdapter().renameAccount(4, "Private")).resolves.toMatchObject({ name: "Private" });
    expect(tauri.invoke).toHaveBeenCalledWith("rename_account", { accountId: 4, name: "Private" });
  });

  it("lists the Accounts and reads the device name", async () => {
    const adapter = new TauriDesktopAdapter();
    tauri.invoke.mockResolvedValue([]);
    await expect(adapter.listAccounts()).resolves.toEqual([]);
    expect(tauri.invoke).toHaveBeenCalledWith("list_accounts");
    tauri.invoke.mockResolvedValue(undefined);
    await adapter.signOut(4);
    expect(tauri.invoke).toHaveBeenCalledWith("sign_out", { accountId: 4 });
    await adapter.removeAccount(4);
    expect(tauri.invoke).toHaveBeenCalledWith("remove_account", { accountId: 4 });
    tauri.invoke.mockResolvedValue("Paperless-AI Desktop (pc)");
    await expect(adapter.getDefaultDeviceName()).resolves.toBe("Paperless-AI Desktop (pc)");
    expect(tauri.invoke).toHaveBeenCalledWith("default_device_name");
  });
});

describe("createDesktopAdapter", () => {
  it("uses the fake in a plain browser", () => {
    expect(isTauriRuntime({})).toBe(false);
    expect(createDesktopAdapter({})).toBeInstanceOf(FakeDesktopAdapter);
  });

  it("uses Tauri when the Tauri internals exist", () => {
    const tauriWindow = { __TAURI_INTERNALS__: {} };
    expect(isTauriRuntime(tauriWindow)).toBe(true);
    expect(createDesktopAdapter(tauriWindow)).toBeInstanceOf(TauriDesktopAdapter);
  });

  it("uses the fake when there is no window", () => {
    expect(createDesktopAdapter(undefined)).toBeInstanceOf(FakeDesktopAdapter);
  });
});
