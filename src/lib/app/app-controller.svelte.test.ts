import { describe, expect, it, onTestFinished, vi } from "vitest";
import type { Account } from "../tauri/desktop-adapter";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { AppController } from "./app-controller.svelte";

const URL = "https://paperless.example.com";
const anna: Account = { id: 1, kind: "paperlessAi", instanceUrl: URL, userId: "1", displayName: "Anna", name: "Private" };
const bob: Account = { ...anna, id: 2, userId: "2", displayName: "bob", name: "Company" };

const both = () =>
  new FakeDesktopAdapter({
    accounts: [
      { account: anna, signedIn: true },
      { account: bob, signedIn: false },
    ],
  });

describe("AppController", () => {
  it("shows the connect screen, without a way back, while there is no Account", async () => {
    const app = new AppController(new FakeDesktopAdapter());
    expect(app.view).toBe("loading");
    await app.load();
    expect(app.view).toBe("connect");
    expect(app.canCancelSignIn).toBe(false);
  });

  it("starts on the first Account and lists all in the order they were added", async () => {
    const app = new AppController(both());
    await app.load();
    expect(app.view).toBe("main");
    expect(app.page).toBe("account");
    expect(app.sessions.map((session) => [session.account.name, session.state])).toEqual([
      ["Private", "signedIn"],
      ["Company", "signedOut"],
    ]);
    expect(app.selected?.account).toEqual(anna);
  });

  it("opens Accounts and the pages of the app", async () => {
    const app = new AppController(both());
    await app.load();
    app.openAccount(2);
    expect(app.selected?.id).toBe(2);
    app.openPage("settings");
    expect(app.page).toBe("settings");
    app.openAccount(1);
    expect(app.page).toBe("account");
    expect(app.selected?.id).toBe(1);
  });

  it("shows the connect screen when the Accounts cannot be read, and keeps those it shows", async () => {
    const fake = both();
    fake.failNext("listAccounts");
    const app = new AppController(fake);
    await app.load();
    expect(app.view).toBe("connect");
    await app.load();
    expect(app.sessions).toHaveLength(2);
    fake.failNext("listAccounts");
    await app.load();
    expect(app.sessions).toHaveLength(2);
  });

  it("opens the sign-in and goes back to the Account that was open", async () => {
    const app = new AppController(both());
    await app.load();
    app.openAccount(2);
    app.openSignIn();
    expect(app.view).toBe("connect");
    expect(app.canCancelSignIn).toBe(true);
    app.cancelSignIn();
    expect(app.view).toBe("main");
    expect(app.selected?.id).toBe(2);
  });

  it("adds the Account of a sign-in, asks for its name and opens its tab", async () => {
    const fake = both();
    const app = new AppController(fake);
    await app.load();
    app.openPage("settings");
    app.openSignIn();
    const outcome = await fake.signInWithApiKey({ url: "https://new.example", apiKey: "pai_demo_anna" });
    if (outcome.kind !== "signedIn") throw new Error("not signed in");
    app.signedIn(outcome);
    expect(app.view).toBe("setup");
    await app.setup?.saveName();
    expect(app.setup, "no other Account has Watched Folders").toBeNull();
    expect(app.alreadyAdded).toBe(false);
    expect(app.view).toBe("main");
    expect(app.page).toBe("account");
    expect(app.sessions.map((session) => session.id)).toEqual([1, 2, 3]);
    expect(app.selected?.id).toBe(3);
  });

  it("says so when the added Account was there already, until its tab is left", async () => {
    const app = new AppController(both());
    await app.load();
    const again = { kind: "signedIn", account: bob, added: false } as const;
    app.openSignIn();
    app.signedIn(again);
    expect(app.view).toBe("main");
    expect(app.selected?.id).toBe(2);
    expect(app.alreadyAdded).toBe(true);
    app.openPage("info");
    app.openAccount(2);
    expect(app.alreadyAdded).toBe(false);

    app.openSignIn(2);
    app.signedIn(again);
    expect(app.alreadyAdded, "the user signed in to this one on purpose").toBe(false);
    app.openSignIn(1);
    app.signedIn(again);
    expect(app.alreadyAdded).toBe(true);
  });

  it("skips the steps for a new Account whose database cannot be opened", async () => {
    const app = new AppController(both());
    await app.load();
    app.signedIn({ kind: "unavailable", account: { ...anna, id: 3 }, added: true });
    expect(app.view).toBe("main");
    expect(app.selected?.status).toBe("unavailable");
  });

  it("keeps the session of an Account the user signs in to again", async () => {
    const app = new AppController(both());
    await app.load();
    const session = app.sessions[1];
    app.signedIn({ kind: "signedIn", account: { ...bob, displayName: "Bob" }, added: false });
    expect(app.sessions).toHaveLength(2);
    expect(app.selected).toBe(session);
    expect(session.state).toBe("signedIn");
    expect(session.account.displayName).toBe("Bob");
  });

  it("takes back that a sign-out failed once the user signed in again", async () => {
    const fake = both();
    const app = new AppController(fake);
    await app.load();
    const session = app.sessions[1];
    fake.failNext("signOut", "the system keyring is not available");
    await session.signOut();
    await app.load();
    expect(session.signOutFailed, "reading the Accounts says nothing about it").toBe(true);
    app.signedIn({ kind: "signedIn", account: bob, added: false });
    expect(session.signOutFailed).toBe(false);
  });

  it("does not let a list read before a sign-in undo it", async () => {
    const fake = both();
    const app = new AppController(fake);
    const release = fake.holdNext("listAccounts");
    const loading = app.load();
    const outcome = await fake.signInWithApiKey({ url: "https://new.example", apiKey: "pai_demo_anna" });
    if (outcome.kind !== "signedIn") throw new Error("not signed in");
    app.signedIn(outcome);
    release();
    await loading;
    expect(app.selected?.id).toBe(3);
    await vi.waitFor(() => expect(app.sessions.map((session) => session.id)).toEqual([1, 2, 3]));
    expect(app.selected?.id).toBe(3);
  });

  it("does not lose a change of another Account when a sign-in finishes meanwhile", async () => {
    const fake = both();
    const app = new AppController(fake);
    onTestFinished(app.watchChanges());
    await app.load();
    fake.holdNext("listAccounts");
    fake.unlockKeyring(bob);
    app.signedIn({ kind: "signedIn", account: anna, added: false });
    await vi.waitFor(() => expect(app.sessions[1].state).toBe("signedIn"));
  });

  it("reads the Accounts again after a sign-out, which may have unlocked the keyring", async () => {
    const fake = both();
    const app = new AppController(fake);
    onTestFinished(app.watchChanges());
    await app.load();
    fake.forAccount(2).state.signedIn = true;
    await app.sessions[0].signOut();
    await vi.waitFor(() => expect(app.sessions.map((session) => session.state)).toEqual(["signedOut", "signedIn"]));
  });

  // The backend's event can say it before the command answers, and the other way round.
  for (const watching of [true, false]) {
    it(`opens the neighbour of a removed Account (${watching ? "with" : "without"} the event)`, async () => {
      const cara: Account = { ...anna, id: 3, userId: "3", displayName: "Cara", name: "Club" };
      const fake = new FakeDesktopAdapter({ accounts: [anna, bob, cara].map((account) => ({ account, signedIn: true })) });
      const app = new AppController(fake);
      if (watching) onTestFinished(app.watchChanges());
      await app.load();
      const remove = async (id: number) => {
        const session = app.sessions.find((candidate) => candidate.id === id)!;
        session.askRemove();
        await session.confirmRemove();
        await vi.waitFor(() => expect(app.sessions.some((candidate) => candidate.id === id)).toBe(false));
      };
      app.openAccount(2);
      await remove(2);
      expect(app.selected?.id, "the next one").toBe(3);
      await remove(3);
      expect(app.selected?.id, "the last tab has only one before it").toBe(1);
      await remove(1);
      expect(app.selected).toBeNull();
      expect(app.view).toBe("connect");
      expect(app.canCancelSignIn).toBe(false);
    });
  }

  it("does not let a list read before a removal bring the Account back", async () => {
    const fake = both();
    const app = new AppController(fake);
    await app.load();
    const release = fake.holdNext("listAccounts");
    const loading = app.load();
    app.sessions[0].askRemove();
    await app.sessions[0].confirmRemove();
    release();
    await loading;
    expect(app.sessions.map((session) => session.id)).toEqual([2]);
  });

  it("follows a keyring that is unlocked later", async () => {
    const fake = both();
    const app = new AppController(fake);
    const stop = app.watchChanges();
    await app.load();
    await Promise.resolve();
    const session = app.sessions[1];
    fake.unlockKeyring(bob);
    await vi.waitFor(() => expect(session.state).toBe("signedIn"));
    expect(app.sessions[1]).toBe(session);
    expect(app.selected?.id, "the open tab stays").toBe(1);
    stop();
  });

  it("stops following the Accounts when the window closes", async () => {
    const fake = both();
    const app = new AppController(fake);
    const stop = app.watchChanges();
    await app.load();
    await vi.waitFor(() => expect(app.sessions[0].status).toBe("synchronized"));
    stop();
    fake.forAccount(1).setSyncStatus("offline");
    expect(app.sessions[0].status).toBe("synchronized");
  });
});
