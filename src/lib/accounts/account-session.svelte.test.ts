import { describe, expect, it, onTestFinished, vi } from "vitest";
import { PROGRESS_RELOAD_MS } from "../problems/problems-controller.svelte";
import type { Account, AccountState } from "../tauri/desktop-adapter";
import { DEMO_FAILED_SYNCHRONIZATIONS, DEMO_WATCHED_FOLDERS, FakeDesktopAdapter, type FakeOptions } from "../tauri/fake-desktop-adapter";
import { AccountSession } from "./account-session.svelte";

const anna: Account = {
  id: 1, kind: "paperlessAi", instanceUrl: "https://paperless.example.com", userId: "1", displayName: "Anna", name: "Private",
};
const ngx: Account = { ...anna, kind: "paperlessNgx" };

function setup(options: FakeOptions = {}, account = anna, state: AccountState = "signedIn") {
  const fake = new FakeDesktopAdapter({ account, ...options });
  return { fake, session: new AccountSession(fake, { account, state, signedIn: state !== "signedOut" }) };
}

describe("AccountSession", () => {
  it("follows Synchronization without any screen being open", async () => {
    const { fake, session } = setup();
    expect(session.status).toBe("loading");
    await vi.waitFor(() => expect(session.status).toBe("synchronized"));

    fake.setSyncStatus("synchronizing");
    fake.emitSyncProgress({ currentFile: "a.pdf", done: 3, total: 10, bytesPerSecond: 1 });
    expect(session.status).toBe("synchronizing");
    expect(session.syncStatus.view).toMatchObject({ done: 3, total: 10 });
  });

  it("counts Failed Synchronizations and shows them as a problem only when idle", async () => {
    const { fake, session } = setup({ failedSynchronizations: DEMO_FAILED_SYNCHRONIZATIONS });
    await vi.waitFor(() => expect(session.status).toBe("problems"));
    expect(session.failedCount).toBe(2);
    fake.setSyncStatus("paused");
    expect(session.status).toBe("paused");
    expect(session.failedCount).toBe(2);
  });

  it("needs a sign-in while the Account is signed out, whatever its Synchronization says", async () => {
    const { session } = setup({}, anna, "signedOut");
    await vi.waitFor(() => expect(session.syncStatus.status).toBe("synchronized"));
    expect(session.status).toBe("signInRequired");
    session.update({ account: anna, state: "signedIn", signedIn: true });
    expect(session.status).toBe("synchronized");
  });

  it("asks nothing of an Account whose database cannot be opened until it can be", async () => {
    const { fake, session } = setup({}, anna, "unavailable");
    expect(session.status).toBe("unavailable");
    expect(session.syncStatus.status).toBeNull();
    session.update({ account: anna, state: "signedIn", signedIn: true });
    await vi.waitFor(() => expect(session.status).toBe("synchronized"));
    fake.setSyncStatus("offline");
    expect(session.status).toBe("offline");
  });

  it("signs out only its own Account and keeps it", async () => {
    const { fake, session } = setup({}, { ...anna, id: 7 });
    const signOut = vi.spyOn(fake, "signOut");
    await session.requestSignOut();
    expect(signOut).toHaveBeenCalledExactlyOnceWith(7);
    expect(session.state).toBe("signedOut");
    expect(await fake.listAccounts()).toMatchObject([{ account: { id: 7 }, state: "signedOut" }]);
  });

  it("stays signed in and says so when the sign-out fails", async () => {
    const { fake, session } = setup();
    fake.failNext("signOut", "the system keyring is not available");
    await session.signOut();
    expect(session.state).toBe("signedIn");
    expect(session.signOutFailed).toBe(true);
    expect(session.signingOut).toBe(false);

    await session.signOut();
    expect(session.state).toBe("signedOut");
    expect(session.signOutFailed).toBe(false);
  });

  it("renames its Account, and keeps the name when that fails", async () => {
    const { fake, session } = setup();
    await session.rename(" Home ");
    expect(session.account.name).toBe("Home");
    fake.failNext("renameAccount");
    await expect(session.rename("Other")).rejects.toBeDefined();
    expect(session.account.name).toBe("Home");
    await session.rename("");
    expect(session.account.name).toBe("Anna");
  });

  it("asks before signing out of Paperless-ngx", async () => {
    const { session } = setup({}, ngx);
    await session.requestSignOut();
    expect(session.confirmingSignOut).toBe(true);
    session.cancelSignOut();
    await session.confirmSignOut();
    expect(session.state, "cancelled").toBe("signedIn");

    await session.requestSignOut();
    await session.confirmSignOut();
    expect(session.confirmingSignOut).toBe(false);
    expect(session.state).toBe("signedOut");
  });

  it("removes its Account only after the question, and says so when that fails", async () => {
    const fake = new FakeDesktopAdapter({ account: anna });
    const onRemoved = vi.fn();
    const session = new AccountSession(fake, { account: anna, state: "signedIn", signedIn: true }, onRemoved);
    const remove = vi.spyOn(fake, "removeAccount");
    await session.confirmRemove();
    session.askRemove();
    session.cancelRemove();
    await session.confirmRemove();
    expect(remove).not.toHaveBeenCalled();

    session.askRemove();
    remove.mockRejectedValueOnce("the system keyring is not available");
    await session.confirmRemove();
    expect([session.removeFailed, session.confirmingRemoval, session.removing]).toEqual([true, false, false]);
    expect(onRemoved).not.toHaveBeenCalled();

    session.askRemove();
    const removing = session.confirmRemove();
    session.cancelRemove();
    expect([session.confirmingRemoval, session.removing], "too late to cancel").toEqual([true, true]);
    await removing;
    expect(session.removeFailed).toBe(false);
    expect(onRemoved).toHaveBeenCalledOnce();
    expect(remove).toHaveBeenLastCalledWith(1);
  });

  it("forgets the problems of a removed Watched Folder and of excluded files", async () => {
    const { fake, session } = setup({
      failedSynchronizations: DEMO_FAILED_SYNCHRONIZATIONS,
      watchedFolders: DEMO_WATCHED_FOLDERS,
    });
    await vi.waitFor(() => expect(session.failedCount).toBe(2));
    await session.folders.load();
    // Excluding a file changes no overall state, so no event says so.
    fake.recordFailedSynchronizations(DEMO_FAILED_SYNCHRONIZATIONS.slice(0, 1));
    session.folders.toggleExclusions(DEMO_WATCHED_FOLDERS[0].id);
    session.folders.patternDraft = "*.docx";
    const read = vi.spyOn(fake.forAccount(1), "listFailedSynchronizations");
    await session.folders.addPattern();
    expect(read).toHaveBeenCalledOnce();

    session.folders.askRemove(session.folders.folders[0]);
    await session.folders.confirmRemove();
    await vi.waitFor(() => expect(session.failedCount).toBe(0));
    expect(session.status).toBe("synchronized");
  });

  it("shows new failures while a run is still going on", async () => {
    vi.useFakeTimers();
    onTestFinished(() => void vi.useRealTimers());
    const { fake, session } = setup();
    fake.setSyncStatus("synchronizing");
    await vi.advanceTimersByTimeAsync(0);
    fake.recordFailedSynchronizations(DEMO_FAILED_SYNCHRONIZATIONS);
    const read = vi.spyOn(fake.forAccount(1), "listFailedSynchronizations");
    for (const done of [1, 2, 3]) fake.emitSyncProgress({ currentFile: "a.pdf", done, total: 10, bytesPerSecond: 1 });
    await vi.advanceTimersByTimeAsync(PROGRESS_RELOAD_MS);
    expect(session.failedCount).toBe(2);
    expect(read).toHaveBeenCalledOnce();

    fake.emitSyncProgress({ currentFile: "a.pdf", done: 4, total: 10, bytesPerSecond: 1 });
    session.stop();
    await vi.advanceTimersByTimeAsync(PROGRESS_RELOAD_MS);
    expect(read, "not after it stopped").toHaveBeenCalledOnce();
  });

  it("signs out of an Account whose database cannot be opened", async () => {
    const { session } = setup({}, { ...anna, instanceUrl: "https://broken.example" }, "unavailable");
    expect(session.signedIn).toBe(true);
    await session.signOut();
    expect([session.state, session.signedIn]).toEqual(["unavailable", false]);
  });
});
