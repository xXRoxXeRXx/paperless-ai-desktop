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

  it("signs out to the connect screen, also when the Instance cannot be told", async () => {
    const fake = new FakeDesktopAdapter({ account: anna });
    const app = new AppController(fake);
    await app.load();

    await app.signOut();
    expect(app.view).toBe("connect");
    expect(await fake.getAccount()).toEqual({ kind: "signedOut" });

    const failing = new FakeDesktopAdapter({ account: anna });
    failing.failAlways("signOut", new Error("offline"));
    const offline = new AppController(failing);
    await offline.load();
    await offline.signOut();
    expect(offline.view).toBe("connect");
    expect(offline.signingOut).toBe(false);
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
