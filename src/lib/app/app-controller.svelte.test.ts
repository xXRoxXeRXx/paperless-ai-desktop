import { describe, expect, it } from "vitest";
import type { DesktopAdapter } from "../tauri/desktop-adapter";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { AppController } from "./app-controller.svelte";

const URL = "https://paperless.example.com";
const anna = { kind: "paperlessAi" as const, instanceUrl: URL, userId: "1", displayName: "Anna" };
const bob = { kind: "paperlessAi" as const, instanceUrl: URL, userId: "2", displayName: "bob" };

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
    const adapter = Object.assign(new FakeDesktopAdapter(), {
      getAccount: async () => {
        throw new Error("keyring");
      },
    });
    const app = new AppController(adapter);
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
      const app = new AppController(fake);
      app.apply({ kind: "accountChanged", account: bob });

      await app.confirmReset();

      expect(fake.state.syncHistoryResets).toBe(1);
      expect(fake.state.binding).toEqual({ instanceUrl: URL, userId: "2", kind: "paperlessAi" });
      expect(app.pendingAccount).toBeNull();
      expect(app.view).toBe("main");
      expect(app.account).toEqual(bob);
    });

    it("signs out again on cancel and keeps the history", async () => {
      const fake = bobAfterAnna();
      const app = new AppController(fake);
      app.apply({ kind: "accountChanged", account: bob });

      await app.cancelReset();

      expect(fake.state.account).toBeNull();
      expect(fake.state.syncHistoryResets).toBe(0);
      expect(fake.state.binding).toEqual({ instanceUrl: URL, userId: "1" });
      expect(app.pendingAccount).toBeNull();
      expect(app.view).toBe("connect");
    });

    it("keeps the question open when the reset fails", async () => {
      const adapter = Object.assign(bobAfterAnna(), {
        resetSyncHistory: async () => {
          throw new Error("database locked");
        },
      }) as DesktopAdapter;
      const app = new AppController(adapter);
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
    expect(fake.state.account).toBeNull();
    expect(fake.state.binding).toEqual({ instanceUrl: URL, userId: "1", kind: "paperlessAi" });

    const failing = Object.assign(new FakeDesktopAdapter({ account: anna }), {
      signOut: async () => {
        throw new Error("offline");
      },
    });
    const offline = new AppController(failing);
    await offline.load();
    await offline.signOut();
    expect(offline.view).toBe("connect");
    expect(offline.signingOut).toBe(false);
  });
});
