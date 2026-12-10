import { describe, expect, it } from "vitest";
import { DEFAULT_PREFERENCES } from "../settings/preferences";
import { FakeDesktopAdapter } from "./fake-desktop-adapter";

describe("FakeDesktopAdapter scenarios", () => {
  it("fails the next call only", async () => {
    const fake = new FakeDesktopAdapter();
    fake.failNext("getPreferences", new Error("locked"));
    await expect(fake.getPreferences()).rejects.toThrow("locked");
    await expect(fake.getPreferences()).resolves.toEqual(DEFAULT_PREFERENCES);
  });

  it("fails every call and stores nothing", async () => {
    const fake = new FakeDesktopAdapter();
    fake.failAlways("setPreferences");
    await expect(fake.setPreferences({ ...DEFAULT_PREFERENCES, accent: "green" })).rejects.toThrow("setPreferences failed");
    await expect(fake.setPreferences({ ...DEFAULT_PREFERENCES, accent: "blue" })).rejects.toThrow();
    expect((await fake.getPreferences()).accent).toBe("iris");
  });

  it("answers a held call late, with what it read when it was made", async () => {
    const fake = new FakeDesktopAdapter({ instanceVersion: "4.9.2" });
    const release = fake.holdNext("getInstanceInfo");
    let answered = false;
    const reading = fake.getInstanceInfo().then((info) => {
      answered = true;
      return info;
    });
    await Promise.resolve();
    fake.storeInstanceInfo({ version: "4.10.0" });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(answered).toBe(false);

    release();

    expect((await reading).version).toBe("4.9.2");
    expect((await fake.getInstanceInfo()).version).toBe("4.10.0");
  });

  it("the fake refuses a parallelism outside 1..8", async () => {
    const fake = new FakeDesktopAdapter();
    await expect(fake.setPreferences({ ...DEFAULT_PREFERENCES, uploadParallelism: 9 })).rejects.toMatch("between 1 and 8");
    await expect(fake.setPreferences({ ...DEFAULT_PREFERENCES, uploadParallelism: 0 })).rejects.toMatch("between 1 and 8");
    expect(await fake.getPreferences()).toEqual(DEFAULT_PREFERENCES);
  });
});
