import { beforeEach, describe, expect, it, vi } from "vitest";

const tauri = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));

import { TauriDesktopAdapter, createDesktopAdapter, isTauriRuntime } from "./desktop-adapter";
import { FakeDesktopAdapter, demoCheck, normaliseUrl } from "./fake-desktop-adapter";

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
  });

  it("has a demo answer for every outcome", () => {
    expect(demoCheck("https://paperless.example.com")).toEqual({
      kind: "connected", url: "https://paperless.example.com", archiveMode: "builtin", encrypted: true, version: "4.9.0",
    });
    expect(demoCheck("http://192.168.1.5:3000")).toMatchObject({ kind: "connected", encrypted: false });
    expect(demoCheck("https://companion.example")).toMatchObject({ kind: "connected", archiveMode: "paperless" });
    expect(demoCheck("https://old.example")).toEqual({ kind: "versionTooOld", found: "4.8.2" });
    expect(demoCheck("https://setup.example")).toEqual({ kind: "archiveNotSetUp" });
    expect(demoCheck("http://paperless.example.com")).toEqual({ kind: "httpRefused" });
    expect(demoCheck("https://missing.example")).toEqual({ kind: "notFound" });
    expect(demoCheck("https://")).toEqual({ kind: "notFound" });
  });
});

describe("TauriDesktopAdapter", () => {
  beforeEach(() => tauri.invoke.mockReset());

  it("reads the version through the get_app_version command", async () => {
    tauri.invoke.mockResolvedValue("0.1.0");
    await expect(new TauriDesktopAdapter().getAppVersion()).resolves.toBe("0.1.0");
    expect(tauri.invoke).toHaveBeenCalledWith("get_app_version");
  });

  it("checks an address through the check_instance command", async () => {
    tauri.invoke.mockResolvedValue({ kind: "notFound" });
    await expect(new TauriDesktopAdapter().checkInstance("nas.local")).resolves.toEqual({ kind: "notFound" });
    expect(tauri.invoke).toHaveBeenCalledWith("check_instance", { url: "nas.local" });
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
