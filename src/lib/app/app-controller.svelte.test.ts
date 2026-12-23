import { describe, expect, it, vi } from "vitest";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { AppController } from "./app-controller.svelte";

const URL = "https://paperless.example.com";
const anna = { id: 1, kind: "paperlessAi" as const, instanceUrl: URL, userId: "1", displayName: "Anna" };
const broken = { ...anna, instanceUrl: "https://broken.example" };

describe("AppController", () => {
  it("shows the connect screen when nobody is signed in", async () => {
    const app = new AppController(new FakeDesktopAdapter());
    expect(app.view).toBe("loading");
    await app.load();
    expect(app.view).toBe("connect");
  });

  it("opens the main window for a stored Account", async () => {
    const app = new AppController(new FakeDesktopAdapter({ account: anna }));
    await app.load();
    expect(app.view).toBe("main");
    expect(app.account).toEqual(anna);
  });

  it("switches to the main window after signing in", async () => {
    const app = new AppController(new FakeDesktopAdapter());
    await app.load();
    app.apply({ kind: "signedIn", account: anna });
    expect(app.view).toBe("main");
  });

  it("treats an unreadable keyring as signed out", async () => {
    const fake = new FakeDesktopAdapter();
    fake.failAlways("getAccount", new Error("keyring"));
    const app = new AppController(fake);
    await app.load();
    expect(app.view).toBe("connect");
  });

  it("shows an Account whose database cannot be opened, until signing out", async () => {
    const fake = new FakeDesktopAdapter({ account: broken });
    const app = new AppController(fake);
    await app.load();
    expect(app.view).toBe("unavailable");
    expect(app.unavailableAccount).toEqual(broken);
    expect(app.account).toBeNull();

    await app.signOut();
    expect(app.view).toBe("connect");
    expect(await fake.getAccount()).toEqual({ kind: "signedOut" });

    app.apply({ kind: "unavailable", account: broken });
    expect(app.view).toBe("unavailable");
    app.apply({ kind: "signedIn", account: anna });
    expect(app.view).toBe("main");
  });

  it("signs out to the connect screen", async () => {
    const fake = new FakeDesktopAdapter({ account: anna });
    const app = new AppController(fake);
    await app.load();

    await app.signOut();
    expect(app.view).toBe("connect");
    expect(await fake.getAccount()).toEqual({ kind: "signedOut" });
  });

  it("keeps showing the Account and says so when the sign-out fails", async () => {
    const fake = new FakeDesktopAdapter({ account: anna });
    const app = new AppController(fake);
    await app.load();
    for (const leave of [() => app.signOut(), () => app.signInAgain()]) {
      fake.failNext("signOut", "the system keyring is not available");
      await leave();
      expect(app.view).toBe("main");
      expect(app.account).toEqual(anna);
      expect(app.signOutFailed).toBe(true);
      expect(app.signingOut).toBe(false);
    }

    // Nor can the backend say which Account it shows.
    fake.failNext("signOut");
    fake.failNext("getAccount");
    await app.signOut();
    expect(app.account).toEqual(anna);
    expect(app.signOutFailed).toBe(true);

    await app.signOut();
    expect(app.view).toBe("connect");
    expect(app.signOutFailed).toBe(false);
  });

  it("opens the connect screen to sign in again while another Account is signed in", async () => {
    const bob = { ...anna, id: 2, userId: "2", displayName: "Bob" };
    const fake = new FakeDesktopAdapter({
      accounts: [
        { account: anna, signedIn: true },
        { account: bob, signedIn: true },
      ],
    });
    const app = new AppController(fake);
    await app.load();
    await app.signInAgain();
    expect(app.view).toBe("connect");
    expect(app.canCancelSignIn).toBe(true);

    await app.cancelSignIn();
    expect(app.account).toEqual(bob);
    expect(app.canCancelSignIn).toBe(false);

    await app.signInAgain();
    expect(app.view).toBe("connect");
    expect(app.canCancelSignIn, "no other Account is signed in").toBe(false);
  });

  it("shows the next Account that is still signed in after signing out", async () => {
    const bob = { ...anna, id: 2, userId: "2", displayName: "Bob" };
    const app = new AppController({
      signOut: async () => {},
      getAccount: async () => ({ kind: "signedIn", account: bob }),
      onAccountChanged: async () => () => {},
    });
    app.apply({ kind: "signedIn", account: anna });
    await app.signOut();
    expect(app.view).toBe("main");
    expect(app.account).toEqual(bob);
  });

  it("names the Account it signs out", async () => {
    const fake = new FakeDesktopAdapter({ account: { ...anna, id: 7 } });
    const signOut = vi.spyOn(fake, "signOut");
    const app = new AppController(fake);
    await app.load();
    await app.signOut();
    expect(signOut).toHaveBeenCalledWith(7);
  });

  it("opens the Account once a keyring that was locked at start is unlocked", async () => {
    const fake = new FakeDesktopAdapter();
    const app = new AppController(fake);
    const stop = app.watchChanges();
    await app.load();
    expect(app.view).toBe("connect");
    await Promise.resolve();
    fake.unlockKeyring(anna);
    await vi.waitFor(() => expect(app.view).toBe("main"));
    expect(app.account).toEqual(anna);
    stop();
  });
});
