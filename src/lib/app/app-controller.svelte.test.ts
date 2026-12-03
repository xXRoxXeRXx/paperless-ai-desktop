import { describe, expect, it } from "vitest";
import type { DesktopAdapter } from "../tauri/desktop-adapter";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { AppController } from "./app-controller.svelte";

const anna = { instanceUrl: "https://paperless.example.com", userId: "1", displayName: "Anna" };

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
    app.signedIn(anna);
    expect(app.view).toBe("main");
  });

  it("treats an unreadable keyring as signed out", async () => {
    const adapter = {
      getAccount: async () => {
        throw new Error("keyring");
      },
    } as unknown as DesktopAdapter;
    const app = new AppController(adapter);
    await app.load();
    expect(app.view).toBe("connect");
  });
});
