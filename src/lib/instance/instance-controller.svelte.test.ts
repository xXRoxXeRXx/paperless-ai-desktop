import { describe, expect, it, vi } from "vitest";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { InstanceController } from "./instance-controller.svelte";

const ngx = () => new FakeDesktopAdapter({ instanceKind: "paperlessNgx", archiveMode: null, instanceVersion: "3.5.1" });

describe("InstanceController", () => {
  it("reads the Instance's kind, archive mode and version", async () => {
    const instance = new InstanceController(new FakeDesktopAdapter({ archiveMode: "builtin", instanceVersion: "4.9.2" }));
    expect(instance.loaded).toBe(false);
    await instance.load();
    expect(instance.info).toEqual({ kind: null, archiveMode: "builtin", version: "4.9.2", tikaEnabled: false });
    expect(instance.loaded).toBe(true);
  });

  it("reads again what Synchronization stored meanwhile", async () => {
    const fake = new FakeDesktopAdapter({ archiveMode: "builtin", instanceVersion: "4.9.2" });
    const instance = new InstanceController(fake);
    await instance.load();
    fake.storeInstanceInfo({ version: "4.10.0" });
    await instance.load();
    expect(instance.info?.version).toBe("4.10.0");
  });

  it("is unknown when it cannot be read", async () => {
    const fake = new FakeDesktopAdapter({ archiveMode: "builtin" });
    const instance = new InstanceController(fake);
    await instance.load();
    fake.failNext("getInstanceInfo", new Error("database locked"));
    await instance.load();
    expect(instance.info).toBeNull();
    expect(instance.loaded).toBe(true);
  });

  it("forgets the Instance on sign-out", async () => {
    const fake = ngx();
    const instance = new InstanceController(fake);
    await instance.load();
    fake.failNext("setTikaEnabled", new Error("database locked"));
    await instance.setTikaEnabled(true);

    instance.forget();

    expect(instance.info).toBeNull();
    expect(instance.loaded).toBe(false);
    expect(instance.tikaSaveFailed).toBe(false);
  });

  it("stores the Tika setting", async () => {
    const fake = ngx();
    const instance = new InstanceController(fake);
    await instance.load();

    await instance.setTikaEnabled(true);

    expect(instance.info?.tikaEnabled).toBe(true);
    expect((await fake.getInstanceInfo()).tikaEnabled).toBe(true);
    expect(instance.tikaSaveFailed).toBe(false);
  });

  it("puts the Tika switch back when the setting cannot be stored", async () => {
    const fake = ngx();
    fake.failNext("setTikaEnabled", new Error("database locked"));
    const instance = new InstanceController(fake);
    await instance.load();

    await instance.setTikaEnabled(true);

    expect(instance.info?.tikaEnabled).toBe(false);
    expect(instance.tikaSaveFailed).toBe(true);
  });

  it("keeps the Tika switch when an older read answers after it was flipped", async () => {
    const fake = ngx();
    const instance = new InstanceController(fake);
    await instance.load();

    const release = fake.holdNext("getInstanceInfo");
    const reading = instance.load();
    await instance.setTikaEnabled(true);
    release();
    await reading;

    expect(instance.info?.tikaEnabled).toBe(true);
  });

  it("does not bring back the previous Instance when its read answers after sign-out", async () => {
    const fake = ngx();
    const instance = new InstanceController(fake);

    const release = fake.holdNext("getInstanceInfo");
    const reading = instance.load();
    instance.forget();
    release();
    await reading;

    expect(instance.info).toBeNull();
    expect(instance.loaded).toBe(false);
  });

  it("stores no Tika setting before the Instance is read", async () => {
    const fake = ngx();
    const setTikaEnabled = vi.spyOn(fake, "setTikaEnabled");
    const instance = new InstanceController(fake);
    await instance.setTikaEnabled(true);
    expect(setTikaEnabled).not.toHaveBeenCalled();
    expect((await fake.getInstanceInfo()).tikaEnabled).toBe(false);
  });
});
