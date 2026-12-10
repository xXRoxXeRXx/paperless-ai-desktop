import { describe, expect, it } from "vitest";
import type { DesktopAdapter, InstanceCheck } from "../tauri/desktop-adapter";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { ConnectController, messageFor } from "./connect-controller.svelte";

const builtin: InstanceCheck = {
  kind: "connected",
  url: "https://paperless.example",
  instanceKind: "paperlessAi",
  encrypted: true,
  version: "4.9.0",
};

function controllerWith(instances: Record<string, InstanceCheck>) {
  return new ConnectController(new FakeDesktopAdapter({ instances }));
}

describe("ConnectController", () => {
  it("cannot check an empty address and cannot sign in before a check", () => {
    const controller = controllerWith({});
    expect(controller.canCheck).toBe(false);
    controller.setUrl("   ");
    expect(controller.canCheck).toBe(false);
    controller.setUrl("paperless.example");
    expect(controller.canCheck).toBe(true);
    expect(controller.canSignIn).toBe(false);
    expect(controller.message).toBeNull();
  });

  it("enables sign-in after a successful check", async () => {
    const controller = controllerWith({ "https://paperless.example": builtin });
    controller.setUrl(" paperless.example/ ");
    await controller.check();

    expect(controller.instance).toEqual(builtin);
    expect(controller.canSignIn).toBe(true);
    expect(controller.message).toEqual({ key: "connect_connected_builtin", tone: "success" });
  });

  it.each<[InstanceCheck, string]>([
    [{ kind: "versionTooOld", found: "4.8.1" }, "connect_version_too_old"],
    [{ kind: "archiveNotSetUp" }, "connect_archive_not_set_up"],
    [{ kind: "httpRefused" }, "connect_http_refused"],
    [{ kind: "notFound" }, "connect_not_found"],
  ])("keeps sign-in disabled for %o", async (answer, key) => {
    const controller = controllerWith({ "https://nas.example": answer });
    controller.setUrl("nas.example");
    await controller.check();

    expect(controller.canSignIn).toBe(false);
    expect(controller.message?.key).toBe(key);
    expect(controller.message?.tone).toBe("danger");
  });

  it("disables sign-in again when the address is edited", async () => {
    const controller = controllerWith({ "https://paperless.example": builtin });
    controller.setUrl("paperless.example");
    await controller.check();
    expect(controller.canSignIn).toBe(true);

    controller.setUrl("paperless.example.org");
    expect(controller.canSignIn).toBe(false);
    expect(controller.result).toBeNull();
  });

  it("is checking while the answer is outstanding", async () => {
    const controller = controllerWith({ "https://paperless.example": builtin });
    controller.setUrl("paperless.example");
    const pending = controller.check();
    expect(controller.checking).toBe(true);
    expect(controller.canCheck).toBe(false);
    expect(controller.canSignIn).toBe(false);
    await pending;
    expect(controller.checking).toBe(false);
  });

  it("ignores the answer for an address that was edited meanwhile", async () => {
    let answer!: (check: InstanceCheck) => void;
    const adapter: DesktopAdapter = Object.assign(new FakeDesktopAdapter(), {
      checkInstance: () => new Promise<InstanceCheck>((resolve) => (answer = resolve)),
    });
    const controller = new ConnectController(adapter);
    controller.setUrl("paperless.example");
    const pending = controller.check();
    controller.setUrl("other.example");
    answer(builtin);
    await pending;

    expect(controller.result).toBeNull();
    expect(controller.canSignIn).toBe(false);
    expect(controller.checking).toBe(false);
  });

  it("treats a failing backend call as no Paperless-AI found", async () => {
    const adapter: DesktopAdapter = Object.assign(new FakeDesktopAdapter(), {
      checkInstance: async (): Promise<InstanceCheck> => {
        throw new Error("backend unavailable");
      },
    });
    const controller = new ConnectController(adapter);
    controller.setUrl("paperless.example");
    await controller.check();
    expect(controller.message?.key).toBe("connect_not_found");
  });

  it("reports the checked Instance on each check and edit", async () => {
    const reports: (string | null)[] = [];
    const controller = new ConnectController(
      new FakeDesktopAdapter({ instances: { [builtin.url]: builtin } }),
      (instance) => reports.push(instance?.url ?? null),
    );
    controller.setUrl(builtin.url);
    await controller.check();
    controller.setUrl("https://other.example");
    // Typing, the start of the check, its result, then typing again.
    expect(reports).toEqual([null, null, builtin.url, null]);
  });

  it("names the kind of Instance, Companion Mode and the refused host", () => {
    expect(messageFor(builtin)).toEqual({ key: "connect_connected_builtin", tone: "success" });
    expect(messageFor({ ...builtin, instanceKind: "paperlessNgx", version: null })).toEqual({
      key: "connect_connected_ngx",
      tone: "success",
    });
    expect(messageFor({ kind: "companionMode" })).toEqual({ key: "connect_companion_mode", tone: "info" });
    expect(messageFor({ kind: "hostNotAllowed", host: "nas" })).toEqual({
      key: "connect_host_not_allowed",
      values: { host: "nas" },
      tone: "danger",
    });
  });

  it("allows sign-in for Paperless-ngx but not for Companion Mode", async () => {
    const controller = controllerWith({ "https://companion.example": { kind: "companionMode" } });
    controller.setUrl("ngx3.example");
    await controller.check();
    expect(controller.instance?.instanceKind).toBe("paperlessNgx");
    expect(controller.canSignIn).toBe(true);
    controller.setUrl("companion.example");
    await controller.check();
    expect(controller.instance).toBeNull();
    expect(controller.canSignIn).toBe(false);
  });

  it("passes the found version", () => {
    expect(messageFor({ kind: "versionTooOld", found: "4.8.1" }).values).toEqual({ found: "4.8.1" });
  });
});
