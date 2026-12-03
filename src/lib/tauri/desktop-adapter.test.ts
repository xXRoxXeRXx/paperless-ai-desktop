import { beforeEach, describe, expect, it, vi } from "vitest";

const tauri = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));

import { TauriDesktopAdapter, createDesktopAdapter, isTauriRuntime } from "./desktop-adapter";
import { FakeDesktopAdapter } from "./fake-desktop-adapter";

describe("FakeDesktopAdapter", () => {
  it("returns a development version by default", async () => {
    await expect(new FakeDesktopAdapter().getAppVersion()).resolves.toBe("0.0.0-dev");
  });

  it("returns the version it was given", async () => {
    await expect(new FakeDesktopAdapter({ appVersion: "1.2.3" }).getAppVersion()).resolves.toBe("1.2.3");
  });
});

describe("TauriDesktopAdapter", () => {
  beforeEach(() => tauri.invoke.mockReset());

  it("reads the version through the get_app_version command", async () => {
    tauri.invoke.mockResolvedValue("0.1.0");
    await expect(new TauriDesktopAdapter().getAppVersion()).resolves.toBe("0.1.0");
    expect(tauri.invoke).toHaveBeenCalledWith("get_app_version");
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
