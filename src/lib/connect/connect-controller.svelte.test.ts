import { describe, expect, it, vi } from "vitest";
import type { InstanceCheck } from "../tauri/desktop-adapter";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { ConnectController, messageFor } from "./connect-controller.svelte";

const builtin: InstanceCheck = {
  kind: "connected",
  url: "https://paperless.example",
  instanceKind: "paperlessAi",
  encrypted: true,
  version: "4.9.0",
  passwordSignIn: true,
  singleSignOn: "notOffered",
  providers: [],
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
    expect(controller.message).toBeNull();
    expect(controller.atSignIn).toBe(true);
  });

  it.each<[InstanceCheck, string]>([
    [{ kind: "versionTooOld", found: "4.8.1" }, "connect_version_too_old"],
    [{ kind: "archiveNotSetUp" }, "connect_archive_not_set_up"],
    [{ kind: "httpRefused" }, "connect_http_refused"],
    [{ kind: "notFound" }, "connect_not_found"],
    [{ kind: "unreachable", localNetworkPermission: false }, "connect_unreachable"],
    [{ kind: "unreachable", localNetworkPermission: true }, "connect_unreachable_local_network"],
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
    const fake = new FakeDesktopAdapter({ instances: { [builtin.url]: builtin } });
    const release = fake.holdNext("checkInstance");
    const controller = new ConnectController(fake);
    controller.setUrl("paperless.example");
    const pending = controller.check();
    controller.setUrl("other.example");
    release();
    await pending;

    expect(controller.result).toBeNull();
    expect(controller.canSignIn).toBe(false);
    expect(controller.checking).toBe(false);
  });

  it("treats a failing backend call as no Paperless-AI found", async () => {
    const fake = new FakeDesktopAdapter();
    fake.failAlways("checkInstance", new Error("backend unavailable"));
    const controller = new ConnectController(fake);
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

  it("goes back to the address and keeps it", async () => {
    const controller = controllerWith({ [builtin.url]: builtin });
    controller.setUrl("paperless.example");
    expect(controller.atSignIn).toBe(false);
    await controller.check();
    controller.changeAddress();
    expect(controller.atSignIn).toBe(false);
    expect(controller.url).toBe("paperless.example");
    expect(controller.canCheck).toBe(true);
  });

  it("stays at the sign-in for an Account, whatever the check says", async () => {
    const controller = controllerWith({ [builtin.url]: { kind: "notFound" } });
    controller.open({ id: 1, kind: "paperlessAi", instanceUrl: builtin.url, userId: "1", displayName: "Anna" });
    expect(controller.atSignIn).toBe(true);
    await vi.waitFor(() => expect(controller.message?.key).toBe("connect_not_found"));
    controller.changeAddress();
    expect(controller.atSignIn).toBe(true);
    expect(controller.message?.key).toBe("connect_not_found");
    expect(controller.canSignIn).toBe(false);
  });

  it("names Companion Mode and the refused host", () => {
    expect(messageFor(builtin)).toBeNull();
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
    expect(messageFor({ kind: "versionTooOld", found: "4.8.1" })?.values).toEqual({ found: "4.8.1" });
  });

  describe("with Proxy Headers", () => {
    const account = {
      id: 1, kind: "paperlessAi", instanceUrl: "https://proxy.example.com", userId: "1", displayName: "Anna",
    } as const;

    it("opens the options when a proxy answers and gets through with its header", async () => {
      const onInstanceChange = vi.fn();
      const controller = new ConnectController(new FakeDesktopAdapter(), onInstanceChange);
      controller.setUrl("proxy.example.com");
      expect(controller.options.open).toBe(false);
      await controller.check();
      expect(controller.message).toEqual({ key: "connect_proxy_answers", tone: "danger" });
      expect(controller.options.open).toBe(true);

      controller.options.headers.add();
      expect(controller.message, "an edit discards the check").toBeNull();
      controller.options.headers.edit(controller.options.headers.rows[0].id, { name: "X-Proxy-Auth", value: "demo" });
      await controller.check();
      expect(controller.canSignIn).toBe(true);
      expect(onInstanceChange).toHaveBeenLastCalledWith(controller.instance, {
        proxyHeaders: [{ name: "X-Proxy-Auth", value: "demo" }],
        clientCertificate: { kind: "none" },
      });

      controller.options.headers.edit(controller.options.headers.rows[0].id, { value: "other" });
      expect(controller.canSignIn).toBe(false);
    });

    it("names the row the backend refused until it is edited", async () => {
      const controller = controllerWith({});
      controller.setUrl("paperless.example");
      controller.options.headers.add();
      controller.options.headers.add();
      const [first, second] = controller.options.headers.rows;
      controller.options.headers.edit(first.id, { name: "X-A", value: "a" });
      controller.options.headers.edit(second.id, { name: "Authorization", value: "b" });
      controller.options.open = false;
      await controller.check();
      expect(controller.options.headers.problem).toEqual({ rowId: second.id, kind: "reservedName" });
      expect(controller.options.open).toBe(true);
      expect(controller.message).toBeNull();
      expect(controller.canSignIn).toBe(false);

      controller.options.headers.remove(second.id);
      expect(controller.options.headers.problem).toBeNull();
      await controller.check();
      expect(controller.canSignIn).toBe(true);
    });

    it("checks an Account with its stored headers and keeps, replaces or removes them", async () => {
      const fake = new FakeDesktopAdapter();
      vi.spyOn(fake, "getStoredOptions").mockResolvedValue({ proxyHeaderNames: ["X-Proxy-Auth", "X-Old"], clientCertificate: null });
      const check = vi.spyOn(fake, "checkInstance").mockResolvedValue({ kind: "proxyAnswers" });
      const controller = new ConnectController(fake);
      controller.open(account);
      expect(controller.checking).toBe(true);
      await vi.waitFor(() => expect(controller.message).not.toBeNull());
      expect(check).toHaveBeenLastCalledWith(account.instanceUrl, {
        accountId: 1,
        options: { proxyHeaders: [{ name: "X-Proxy-Auth", value: null }, { name: "X-Old", value: null }], clientCertificate: { kind: "none" } },
      });

      controller.options.headers.edit(controller.options.headers.rows[0].id, { value: "new" });
      controller.options.headers.remove(controller.options.headers.rows[1].id);
      await controller.check();
      expect(check).toHaveBeenLastCalledWith(account.instanceUrl, {
        accountId: 1,
        options: { proxyHeaders: [{ name: "X-Proxy-Auth", value: "new" }], clientCertificate: { kind: "none" } },
      });

      controller.open();
      expect(controller.options.headers.rows).toEqual([]);
      expect(controller.options.open).toBe(false);
    });

    it("keeps the options as the user left them while the stored names arrive", async () => {
      const fake = new FakeDesktopAdapter();
      vi.spyOn(fake, "checkInstance").mockResolvedValue({ kind: "proxyAnswers" });
      vi.spyOn(fake, "getStoredOptions").mockResolvedValue({ proxyHeaderNames: ["X-Old"], clientCertificate: null });
      const controller = new ConnectController(fake);
      controller.open(account);
      expect(controller.optionsUnknown).toBe(true);
      controller.options.open = true;
      await vi.waitFor(() => expect(controller.optionsUnknown).toBe(false));
      expect(controller.options.open).toBe(true);
      expect(controller.options.headers.rows.map(({ name }) => name)).toEqual(["X-Old"]);
    });

    it("neither checks nor signs in while the stored headers cannot be read, and tries again", async () => {
      const fake = new FakeDesktopAdapter({ instances: { [account.instanceUrl]: builtin } });
      const names = vi.spyOn(fake, "getStoredOptions").mockRejectedValueOnce(new Error("locked")).mockResolvedValue({ proxyHeaderNames: ["X-Old"], clientCertificate: null });
      const check = vi.spyOn(fake, "checkInstance").mockResolvedValue(builtin);
      const controller = new ConnectController(fake);
      controller.open(account);
      await vi.waitFor(() => expect(controller.message?.key).toBe("connect_stored_options_unavailable"));
      expect(check).not.toHaveBeenCalled();
      expect(controller.canSignIn).toBe(false);
      expect(controller.optionsUnknown).toBe(true);

      await controller.check();
      expect(names).toHaveBeenCalledTimes(2);
      expect(controller.canSignIn).toBe(true);
      expect(check).toHaveBeenLastCalledWith(account.instanceUrl, {
        accountId: 1,
        options: { proxyHeaders: [{ name: "X-Old", value: null }], clientCertificate: { kind: "none" } },
      });
    });

    it("asks before the headers entered for one server go to another", async () => {
      const fake = new FakeDesktopAdapter();
      const check = vi.spyOn(fake, "checkInstance").mockResolvedValue(builtin);
      const controller = new ConnectController(fake);
      controller.options.headers.add();
      controller.options.headers.edit(controller.options.headers.rows[0].id, { name: "X-A", value: "secret" });
      controller.setUrl("a.example");
      await controller.check();
      expect(check, "entered before the address").toHaveBeenCalledTimes(1);
      controller.setUrl("https://a.example/paperless");
      await controller.check();
      expect(check, "the same server").toHaveBeenCalledTimes(2);

      controller.options.open = false;
      controller.changeAddress();
      controller.setUrl("b.example");
      await controller.check();
      expect(check).toHaveBeenCalledTimes(2);
      expect(controller.message).toEqual({
        key: "connect_options_new_server",
        values: { server: "https://b.example" },
        tone: "info",
      });
      expect(controller.options.open).toBe(true);
      expect(controller.canSignIn).toBe(false);

      controller.setUrl("c.example");
      expect(controller.message).toBeNull();
      await controller.check();
      expect(check, "yet another server").toHaveBeenCalledTimes(2);
      await controller.check();
      expect(check).toHaveBeenCalledTimes(3);
      expect(controller.message).toBeNull();
      expect(controller.canSignIn).toBe(true);
    });

    it("asks, too, when the headers were entered but never sent, unless they are removed", async () => {
      const fake = new FakeDesktopAdapter();
      const check = vi.spyOn(fake, "checkInstance").mockResolvedValue(builtin);
      const controller = new ConnectController(fake);
      controller.setUrl("a.example");
      controller.options.headers.add();
      controller.options.headers.edit(controller.options.headers.rows[0].id, { name: "X-A", value: "secret" });
      controller.setUrl("");
      controller.setUrl("b.example");
      await controller.check();
      expect(check).not.toHaveBeenCalled();

      controller.options.headers.remove(controller.options.headers.rows[0].id);
      await controller.check();
      expect(check).toHaveBeenLastCalledWith("b.example", {
        accountId: undefined,
        options: { proxyHeaders: [], clientCertificate: { kind: "none" } },
      });
    });

    it("drops the stored names when the user left meanwhile", async () => {
      const fake = new FakeDesktopAdapter();
      const release = fake.holdNext("getStoredOptions");
      const check = vi.spyOn(fake, "checkInstance");
      const controller = new ConnectController(fake);
      controller.open(account);
      controller.open();
      release();
      await Promise.resolve();
      expect(controller.checking).toBe(false);
      expect(check).not.toHaveBeenCalled();
    });
  });

  describe("with a Client Certificate", () => {
    const account = {
      id: 1, kind: "paperlessAi", instanceUrl: "https://mtls.example.com", userId: "1", displayName: "Anna",
    } as const;

    async function choose(controller: ConnectController, password: string) {
      await controller.options.certificate.choose("Choose");
      controller.options.certificate.setPassword(password);
    }

    it("opens the options when the server asks for one, and names what is wrong with it", async () => {
      const onInstanceChange = vi.fn();
      const controller = new ConnectController(new FakeDesktopAdapter(), onInstanceChange);
      const { certificate } = controller.options;
      controller.setUrl("mtls.example.com");
      await controller.check();
      expect(controller.message).toEqual({ key: "connect_certificate_missing", tone: "danger" });
      expect(controller.options.open).toBe(true);

      for (const [password, key] of [["stranger", "connect_certificate_refused"], ["expired", "connect_certificate_expired"]]) {
        await choose(controller, password);
        expect(await certificate.use()).toBe(true);
        expect(controller.message, "a new certificate discards the check").toBeNull();
        await controller.check();
        expect(controller.message?.key).toBe(key);
      }

      await choose(controller, "demo");
      await certificate.use();
      await controller.check();
      expect(controller.canSignIn).toBe(true);
      expect(onInstanceChange).toHaveBeenLastCalledWith(controller.instance, {
        proxyHeaders: [],
        clientCertificate: { kind: "checked", id: expect.any(Number) },
      });

      certificate.remove();
      expect(controller.canSignIn).toBe(false);
    });

    it("reads a chosen file before it continues, and sends nothing when that fails", async () => {
      const fake = new FakeDesktopAdapter();
      const check = vi.spyOn(fake, "checkInstance");
      const controller = new ConnectController(fake);
      controller.setUrl("mtls.example.com");
      await choose(controller, "nope");
      await controller.check();
      expect(controller.options.certificate.problem).toBe("wrongPassword");
      expect(controller.options.open).toBe(true);
      expect(check).not.toHaveBeenCalled();

      controller.options.certificate.setPassword("demo");
      expect(controller.options.certificate.problem).toBeNull();
      await controller.check();
      expect(controller.options.certificate.password).toBe("");
      expect(controller.canSignIn).toBe(true);
    });

    it("keeps the certificate in use when the file is not used after all", async () => {
      const controller = controllerWith({});
      const { certificate } = controller.options;
      await choose(controller, "demo");
      await certificate.use();
      const { entered } = certificate;
      await choose(controller, "secret");
      certificate.discardFile();
      expect(certificate.password).toBe("");
      expect(certificate.entered).toEqual(entered);
    });

    it("ignores the answer about a file that is no longer chosen", async () => {
      const fake = new FakeDesktopAdapter();
      const release = fake.holdNext("readClientCertificate");
      const controller = new ConnectController(fake);
      await choose(controller, "demo");
      const using = controller.options.certificate.use();
      controller.open();
      release();
      expect(await using).toBe(false);
      expect(controller.options.certificate.certificate).toBeNull();
      expect(controller.options.certificate.reading).toBe(false);
    });

    it("keeps the stored one for an Account without asking, and asks before a new one goes elsewhere", async () => {
      const fake = new FakeDesktopAdapter();
      const info = { subject: "Laptop", expiresAt: 4_000_000_000_000 };
      vi.spyOn(fake, "getStoredOptions").mockResolvedValue({ proxyHeaderNames: [], clientCertificate: info });
      const check = vi.spyOn(fake, "checkInstance").mockResolvedValue(builtin);
      const controller = new ConnectController(fake);
      controller.open(account);
      await vi.waitFor(() => expect(controller.canSignIn).toBe(true));
      expect(check).toHaveBeenLastCalledWith(account.instanceUrl, {
        accountId: 1,
        options: { proxyHeaders: [], clientCertificate: { kind: "stored" } },
      });

      controller.open();
      controller.setUrl("a.example");
      await choose(controller, "demo");
      await controller.check();
      controller.setUrl("b.example");
      await controller.check();
      expect(controller.message?.key).toBe("connect_options_new_server");
      expect(check).toHaveBeenCalledTimes(2);
    });

    it("asks before a file that is not read yet, or an older Proxy Header, goes to another server", async () => {
      for (const confirm of [false, true]) {
        const fake = new FakeDesktopAdapter();
        const check = vi.spyOn(fake, "checkInstance").mockResolvedValue(builtin);
        const read = vi.spyOn(fake, "readClientCertificate");
        const controller = new ConnectController(fake);
        const { headers, certificate } = controller.options;
        controller.setUrl("a.example");
        headers.add();
        headers.edit(headers.rows[0].id, { name: "X-Proxy-Auth", value: "secret" });
        await choose(controller, "demo");
        controller.setUrl("b.example");
        if (confirm) await certificate.use();
        await controller.check();
        expect(controller.message).toMatchObject({
          key: "connect_options_new_server",
          values: { server: "https://b.example" },
        });
        expect(check).not.toHaveBeenCalled();
        expect(read).toHaveBeenCalledTimes(confirm ? 1 : 0);

        await controller.check();
        expect(check).toHaveBeenCalledOnce();
        expect(controller.canSignIn).toBe(true);
      }
    });

    it("does not ask about options entered only for the new server", async () => {
      const controller = controllerWith({ "https://a.example": builtin, "https://b.example": builtin });
      controller.setUrl("a.example");
      await controller.check();
      controller.setUrl("b.example");
      await choose(controller, "demo");
      await controller.check();
      expect(controller.canSignIn).toBe(true);
    });

    it("stops when the address is edited while the file is read", async () => {
      const fake = new FakeDesktopAdapter();
      const check = vi.spyOn(fake, "checkInstance");
      const controller = new ConnectController(fake);
      controller.setUrl("mtls.example.com");
      await choose(controller, "demo");
      const release = fake.holdNext("readClientCertificate");
      const checking = controller.check();
      expect(controller.checking).toBe(true);
      expect(controller.canCheck).toBe(false);
      controller.setUrl("mtls.exa");
      expect(controller.checking).toBe(false);
      expect(controller.canCheck, "the file is still being read").toBe(false);
      release();
      await checking;
      expect(check).not.toHaveBeenCalled();
      expect(controller.canCheck).toBe(true);
    });

    it("still has the certificate in use after another file was dropped while it was read", async () => {
      const fake = new FakeDesktopAdapter();
      const controller = new ConnectController(fake);
      const { certificate } = controller.options;
      controller.setUrl("mtls.example.com");
      await choose(controller, "demo");
      await certificate.use();
      await choose(controller, "stranger");
      const release = fake.holdNext("readClientCertificate");
      const using = certificate.use();
      certificate.discardFile();
      release();
      expect(await using).toBe(false);
      await controller.check();
      expect(controller.canSignIn).toBe(true);
    });

    it("asks for the file again when the app no longer has the certificate, and forgets it on leaving", async () => {
      const fake = new FakeDesktopAdapter();
      const forget = vi.spyOn(fake, "forgetClientCertificates");
      const controller = new ConnectController(fake);
      controller.setUrl("mtls.example.com");
      await choose(controller, "demo");
      await controller.options.certificate.use();
      await fake.forgetClientCertificates();
      await controller.check();
      expect(controller.message?.key).toBe("connect_certificate_gone");
      expect(controller.options.open).toBe(true);

      forget.mockClear();
      controller.open();
      expect(forget).toHaveBeenCalledOnce();
    });
  });
});
