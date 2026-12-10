import { describe, expect, it, vi } from "vitest";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { AppController } from "./app-controller.svelte";

const URL = "https://paperless.example.com";
const anna = { kind: "paperlessAi" as const, instanceUrl: URL, userId: "1", displayName: "Anna" };
const bob = { kind: "paperlessAi" as const, instanceUrl: URL, userId: "2", displayName: "bob" };

/**
 * Which Account the local Synchronization state belongs to, seen through the adapter: signing in
 * as that Account again answers `signedIn`, as anyone else `accountChanged`.
 */
async function signInAgainAs(fake: FakeDesktopAdapter, apiKey: "pai_demo_anna" | "pai_demo_bob") {
  return (await fake.signInWithApiKey({ url: URL, apiKey })).kind;
}

/** A fake whose state belongs to Anna while Bob is in the keyring. */
function bobAfterAnna() {
  return new FakeDesktopAdapter({ account: bob, binding: { instanceUrl: URL, userId: "1" } });
}

describe("AppController", () => {
  it("shows the connect screen when nobody is signed in", async () => {
    const app = new AppController(new FakeDesktopAdapter());
    expect(app.view).toBe("loading");
    await app.load();
    expect(app.view).toBe("connect");
    expect(app.pendingAccount).toBeNull();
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

  describe("different Account", () => {
    it("asks before anything happens, also at start", async () => {
      const app = new AppController(bobAfterAnna());
      await app.load();
      expect(app.view).toBe("connect");
      expect(app.pendingAccount).toEqual(bob);
      expect(app.account).toBeNull();
    });

    it("resets the sync history on confirm and opens the main window", async () => {
      const fake = bobAfterAnna();
      const reset = vi.spyOn(fake, "resetSyncHistory");
      const app = new AppController(fake);
      app.apply({ kind: "accountChanged", account: bob });

      await app.confirmReset();

      expect(reset).toHaveBeenCalledOnce();
      // The history now belongs to Bob.
      expect(await fake.getAccount()).toEqual({ kind: "signedIn", account: bob });
      expect(app.pendingAccount).toBeNull();
      expect(app.view).toBe("main");
      expect(app.account).toEqual(bob);
    });

    it("signs out again on cancel and keeps the history", async () => {
      const fake = bobAfterAnna();
      const reset = vi.spyOn(fake, "resetSyncHistory");
      const app = new AppController(fake);
      app.apply({ kind: "accountChanged", account: bob });

      await app.cancelReset();

      expect(await fake.getAccount()).toEqual({ kind: "signedOut" });
      expect(reset).not.toHaveBeenCalled();
      // The history still belongs to Anna.
      expect(await signInAgainAs(fake, "pai_demo_anna")).toBe("signedIn");
      expect(app.pendingAccount).toBeNull();
      expect(app.view).toBe("connect");
    });

    it("keeps the question open when the reset fails", async () => {
      const fake = bobAfterAnna();
      fake.failAlways("resetSyncHistory", new Error("database locked"));
      const app = new AppController(fake);
      app.apply({ kind: "accountChanged", account: bob });

      await app.confirmReset();

      expect(app.resetFailed).toBe(true);
      expect(app.resolving).toBe(false);
      expect(app.pendingAccount).toEqual(bob);
      expect(app.view).toBe("connect");
    });
  });

  it("signs out to the connect screen, also when the Instance cannot be told", async () => {
    const fake = new FakeDesktopAdapter({ account: anna });
    const app = new AppController(fake);
    await app.load();

    await app.signOut();
    expect(app.view).toBe("connect");
    expect(await fake.getAccount()).toEqual({ kind: "signedOut" });
    // Signing out keeps the history: it still belongs to Anna.
    expect(await signInAgainAs(fake, "pai_demo_bob")).toBe("accountChanged");

    const failing = new FakeDesktopAdapter({ account: anna });
    failing.failAlways("signOut", new Error("offline"));
    const offline = new AppController(failing);
    await offline.load();
    await offline.signOut();
    expect(offline.view).toBe("connect");
    expect(offline.signingOut).toBe(false);
  });
});
