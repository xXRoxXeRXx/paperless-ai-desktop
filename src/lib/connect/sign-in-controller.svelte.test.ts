import { describe, expect, it, onTestFinished, vi } from "vitest";
import type { Account, BrowserAnswer, DesktopAdapter, SignInOutcome } from "../tauri/desktop-adapter";
import {
  FAKE_PASSWORD,
  FakeDesktopAdapter,
  LEGACY_API_KEY,
  PASSWORD_LOGIN_DISABLED_MESSAGE,
} from "../tauri/fake-desktop-adapter";
import type { ConnectedInstance } from "./connect-controller.svelte";
import { SignInController, type SignedIn } from "./sign-in-controller.svelte";

const signedInAs = (account: Account): SignedIn => ({ kind: "signedIn", account, added: true });

const URL = "https://paperless.example.com";

/** A checked Instance, as `ConnectController` reports it. */
function checked(url: string, instanceKind: ConnectedInstance["instanceKind"] = "paperlessAi"): ConnectedInstance {
  return { kind: "connected", url, instanceKind, encrypted: true, version: null, passwordSignIn: true, singleSignOn: "notOffered", providers: [] };
}

/** A controller for the checked Paperless-AI Instance at `URL`. */
function at(adapter: DesktopAdapter, signedIn: (status: SignedIn) => void = () => {}) {
  const controller = new SignInController(adapter, signedIn);
  controller.setInstance(checked(URL));
  return controller;
}

function setup(fake = new FakeDesktopAdapter()) {
  const signedIn = vi.fn<(status: SignedIn) => void>();
  const controller = at(fake, signedIn);
  return { fake, controller, signedIn };
}

function fill(controller: SignInController, username: string, password: string) {
  controller.username = username;
  controller.password = password;
}

describe("SignInController with an API Token", () => {
  it("signs in to Paperless-ngx and forgets the token", async () => {
    const { controller, signedIn } = setup();
    controller.setInstance(checked("https://ngx3.example", "paperlessNgx"));
    controller.useApiToken();
    expect(controller.canSubmitApiToken).toBe(false);
    controller.apiToken = "ngx_demo_anna";
    await controller.submit();
    expect(signedIn).toHaveBeenCalledWith(
      signedInAs({ id: 1, kind: "paperlessNgx", instanceUrl: "https://ngx3.example", userId: "3", displayName: "Anna Muster" }),
    );
    expect(controller.apiToken).toBe("");
  });

  it("names the refusal, with the version or host it found", async () => {
    const { controller, signedIn } = setup();
    controller.setInstance(checked("https://ngx3.example", "paperlessNgx"));
    controller.useApiToken();
    controller.apiToken = "wrong";
    await controller.submit();
    expect(controller.message).toEqual({ key: "signin_error_invalid_token" });
    // A refused token is cleared, as a refused API Key is.
    expect(controller.apiToken).toBe("");
    expect(controller.canSubmit).toBe(false);

    controller.apiToken = "ngx_demo_anna";
    controller.setInstance(checked("https://ngxold.example", "paperlessNgx"));
    await controller.submit();
    expect(controller.message).toEqual({ key: "signin_error_ngx_version_too_old", values: { found: "2.15.3" } });

    controller.setInstance(checked("https://ngx-badhost.example", "paperlessNgx"));
    await controller.submit();
    expect(controller.message).toEqual({
      key: "signin_error_host_not_allowed",
      values: { host: "ngx-badhost.example" },
    });
    expect(signedIn).not.toHaveBeenCalled();
    expect(controller.apiToken).toBe("ngx_demo_anna");
  });
});

describe("SignInController with a Paperless-ngx password", () => {
  const NGX = "https://ngx3.example";

  function atNgx(fake = new FakeDesktopAdapter()) {
    const all = setup(fake);
    all.controller.setInstance(checked(NGX, "paperlessNgx"));
    return all;
  }

  it("starts with the password, signs in and forgets it", async () => {
    const { fake, controller, signedIn } = atNgx();
    expect(controller.step).toBe("password");
    fill(controller, "anna", FAKE_PASSWORD);
    await controller.submit();
    expect(signedIn).toHaveBeenCalledWith(
      signedInAs({ id: 1, kind: "paperlessNgx", instanceUrl: NGX, userId: "3", displayName: "Anna Muster" }),
    );
    expect(controller.password).toBe("");
    expect(fake.deviceNames).toEqual([]);
  });

  it("sends the password again with the code and keeps it after a wrong one", async () => {
    const { fake, controller, signedIn } = atNgx();
    const send = vi.spyOn(fake, "signInWithNgxPassword");
    fill(controller, "bob", FAKE_PASSWORD);
    await controller.submit();
    expect(controller.step).toBe("code");
    controller.code = "111111";
    await controller.submit();
    expect(controller.message).toEqual({ key: "signin_error_wrong_code" });
    expect(controller.code).toBe("");
    expect(controller.step).toBe("code");
    controller.code = "123456";
    await controller.submit();
    expect(send).toHaveBeenLastCalledWith({ url: NGX, accountId: undefined, options: undefined, username: "bob", password: FAKE_PASSWORD, code: "123456" });
    expect(signedIn).toHaveBeenCalledOnce();
    expect(controller.password).toBe("");
  });

  it("forgets the password when the user leaves the code step", async () => {
    for (const leave of ["back", "address", "reset"]) {
      const { controller } = atNgx();
      fill(controller, "bob", FAKE_PASSWORD);
      await controller.submit();
      if (leave === "back") controller.backToPassword();
      else if (leave === "address") controller.setInstance(null);
      else controller.reset();
      expect(controller.step).toBe("password");
      expect(controller.password).toBe("");
    }
  });

  it("offers the API Token after refused credentials and unexpected answers only", async () => {
    const { fake, controller } = atNgx();
    fill(controller, "anna", "wrong");
    await controller.submit();
    expect(controller.message).toEqual({ key: "signin_error_wrong_credentials_ngx" });
    expect(controller.password).toBe("");
    expect(controller.offersApiToken).toBe(true);

    const send = vi.spyOn(fake, "signInWithNgxPassword");
    for (const [reason, offered] of [["other", true], ["rateLimited", false], ["unreachable", false]] as const) {
      send.mockResolvedValueOnce({ kind: "failed", reason, message: null });
      fill(controller, "anna", FAKE_PASSWORD);
      await controller.submit();
      expect(controller.offersApiToken).toBe(offered);
    }
    controller.useApiToken();
    expect(controller.step).toBe("apiToken");
    expect(controller.password).toBe("");
  });

  it("asks for a new code after any failure in the code step and keeps the password", async () => {
    const { fake, controller } = atNgx();
    fill(controller, "bob", FAKE_PASSWORD);
    await controller.submit();
    const send = vi.spyOn(fake, "signInWithNgxPassword");
    for (const reason of ["unreachable", "keyringUnavailable", "other"] as const) {
      send.mockResolvedValueOnce({ kind: "failed", reason, message: null });
      controller.code = "123456";
      await controller.submit();
      expect(controller.step).toBe("code");
      expect(controller.code).toBe("");
      expect(controller.password).toBe(FAKE_PASSWORD);
      expect(controller.offersApiToken).toBe(reason === "other");
    }
  });

  it("asks for the password again when it is refused in the code step", async () => {
    const { fake, controller } = atNgx();
    fill(controller, "bob", FAKE_PASSWORD);
    await controller.submit();
    vi.spyOn(fake, "signInWithNgxPassword").mockResolvedValueOnce({ kind: "failed", reason: "wrongCredentials", message: null });
    controller.code = "123456";
    await controller.submit();
    expect(controller.step).toBe("password");
    expect(controller.password).toBe("");
    expect(controller.message).toEqual({ key: "signin_error_wrong_credentials_ngx" });
  });
});

describe("SignInController for an Account the user signs in to again", () => {
  const account = (id: number, userId: string, name: string): Account => ({
    id, kind: "paperlessAi", instanceUrl: URL, userId, displayName: name,
  });

  async function signInAgain(accounts: Account[], apiKey: string) {
    const all = setup(new FakeDesktopAdapter({ accounts: accounts.map((entry) => ({ account: entry, signedIn: false })) }));
    all.controller.reset(1);
    all.controller.useApiKey();
    all.controller.apiKey = apiKey;
    await all.controller.submit();
    const states = async () => (await all.fake.listAccounts()).map((entry) => entry.state);
    return { ...all, states };
  }

  it("continues the Account of the same user", async () => {
    const { controller, signedIn, states } = await signInAgain([account(1, "1", "Anna")], "pai_demo_anna");
    expect(controller.otherUser).toBeNull();
    expect(signedIn).toHaveBeenCalledWith({ kind: "signedIn", account: account(1, "1", "Anna"), added: false });
    expect(await states()).toEqual(["signedIn"]);
  });

  it("asks before it adds another user", async () => {
    const { controller, signedIn, states } = await signInAgain([account(1, "1", "Anna")], "pai_demo_bob");
    expect(controller.otherUser).toEqual({ displayName: "bob", existing: null });
    expect(controller.apiKey).toBe("");
    expect(signedIn).not.toHaveBeenCalled();
    expect(await states()).toEqual(["signedOut"]);
    await controller.acceptOtherUser();
    expect(controller.otherUser).toBeNull();
    expect(signedIn).toHaveBeenCalledWith({ kind: "signedIn", account: account(2, "2", "bob"), added: true });
    expect(await states()).toEqual(["signedOut", "signedIn"]);
  });

  it("offers the Account the other user already has", async () => {
    const both = [account(1, "1", "Anna"), account(2, "2", "bob")];
    const { controller, signedIn, states } = await signInAgain(both, "pai_demo_bob");
    expect(controller.otherUser?.existing).toEqual(both[1]);
    await controller.acceptOtherUser();
    expect(signedIn).toHaveBeenCalledWith({ kind: "signedIn", account: both[1], added: false });
    expect(await states()).toEqual(["signedOut", "signedIn"]);
  });

  it("goes back to the form when the user declines, also when the backend fails", async () => {
    for (const fails of [false, true]) {
      const { fake, controller, signedIn, states } = await signInAgain([account(1, "1", "Anna")], "pai_demo_bob");
      const decline = vi.spyOn(fake, "declineOtherUser");
      if (fails) decline.mockRejectedValue(new Error("gone"));
      await controller.declineOtherUser();
      expect(decline).toHaveBeenCalledOnce();
      expect(controller.otherUser).toBeNull();
      expect(controller.busy).toBe(false);
      expect(signedIn).not.toHaveBeenCalled();
      expect(await states()).toEqual(["signedOut"]);
    }
  });

  it("declines the other user when the sign-in is left without an answer", async () => {
    for (const fails of [false, true]) {
      const { fake, controller } = await signInAgain([account(1, "1", "Anna")], "pai_demo_bob");
      const decline = vi.spyOn(fake, "declineOtherUser");
      if (fails) decline.mockRejectedValue(new Error("gone"));
      controller.reset(3);
      expect(controller.otherUser).toBeNull();
      controller.reset();
      expect(decline).toHaveBeenCalledOnce();
    }
  });

  it("keeps the question when an update cannot be downloaded, and closes it once one installs", async () => {
    const { fake, controller } = await signInAgain([account(1, "1", "Anna")], "pai_demo_bob");
    onTestFinished(controller.watchDeclined());
    fake.state.availableUpdate = { version: "9.9.9", notes: "", date: null };
    fake.state.updateInstallFails = true;
    await fake.prepareUpdate();
    await expect(fake.installUpdate(() => {})).rejects.toThrow();
    await fake.abandonUpdate();
    expect(controller.otherUser).not.toBeNull();

    fake.state.updateInstallFails = false;
    await fake.installUpdate(() => {});
    expect(controller.otherUser).toBeNull();
  });

  it("says why when the other user cannot be added", async () => {
    const { fake, controller, signedIn } = await signInAgain([account(1, "1", "Anna")], "pai_demo_bob");
    fake.failNext("acceptOtherUser");
    await controller.acceptOtherUser();
    expect(controller.otherUser).toBeNull();
    expect(controller.message).toEqual({ key: "signin_error_other" });
    expect(signedIn).not.toHaveBeenCalled();
  });
});

describe("SignInController", () => {
  it("prefills the device name and cuts typed names to 60 characters", async () => {
    const { controller } = setup(new FakeDesktopAdapter({ deviceName: "Paperless-AI Desktop (pc)" }));
    await controller.load();
    expect(controller.deviceName).toBe("Paperless-AI Desktop (pc)");

    controller.setDeviceName("x".repeat(70));
    expect(controller.deviceName).toHaveLength(60);

    await controller.load();
    expect(controller.deviceName).toHaveLength(60);
  });

  it("signs in with the password and reports the Account", async () => {
    const { fake, controller, signedIn } = setup();
    await controller.load();
    expect(controller.canSubmitPassword).toBe(false);
    fill(controller, "anna", FAKE_PASSWORD);
    expect(controller.canSubmitPassword).toBe(true);

    await controller.submit();

    const account = { id: 1, kind: "paperlessAi" as const, instanceUrl: URL, userId: "1", displayName: "Anna" };
    expect(signedIn).toHaveBeenCalledWith({ kind: "signedIn", account, added: true });
    expect(await fake.listAccounts()).toEqual([{ account, state: "signedIn", signedIn: true }]);
    expect(fake.deviceNames).toEqual(["Paperless-AI Desktop (fake-pc)"]);
    expect(controller.password).toBe("");
    expect(controller.failure).toBeNull();
  });

  it("shows the server message on a wrong password and clears the password", async () => {
    const { controller, signedIn } = setup();
    fill(controller, "anna", "wrong");

    await controller.submit();

    expect(controller.message).toEqual({ text: "Invalid username or password" });
    expect(controller.password).toBe("");
    expect(controller.username).toBe("anna");
    expect(controller.step).toBe("password");
    expect(signedIn).not.toHaveBeenCalled();
  });

  it("asks for the two-factor code and signs in with it", async () => {
    const { fake, controller, signedIn } = setup();
    fill(controller, "bob", FAKE_PASSWORD);

    await controller.submit();
    expect(controller.step).toBe("code");
    expect(signedIn).not.toHaveBeenCalled();
    expect(controller.canSubmitCode).toBe(false);

    controller.code = "111111";
    await controller.submit();
    expect(controller.step).toBe("code");
    expect(controller.message).toEqual({ text: "Wrong code" });
    expect(controller.code).toBe("");

    controller.code = "123456";
    await controller.submit();
    expect(signedIn).toHaveBeenCalledWith(signedInAs({ id: 1, kind: "paperlessAi", instanceUrl: URL, userId: "2", displayName: "bob" }));
    expect(fake.deviceNames).toHaveLength(3);
  });

  it("returns to the password step with a message when the ticket expired", async () => {
    const { fake, controller, signedIn } = setup();
    fill(controller, "bob", FAKE_PASSWORD);
    await controller.submit();
    fake.expireTickets();

    controller.code = "123456";
    await controller.submit();

    expect(controller.step).toBe("password");
    expect(controller.password).toBe("");
    expect(controller.code).toBe("");
    expect(controller.message).toEqual({ key: "signin_error_ticket_expired" });
    expect(signedIn).not.toHaveBeenCalled();
  });

  it("goes back to the password step on request", async () => {
    const { controller } = setup();
    fill(controller, "bob", FAKE_PASSWORD);
    await controller.submit();

    controller.backToPassword();

    expect(controller.step).toBe("password");
    expect(controller.password).toBe("");
    expect(controller.username).toBe("bob");
  });

  it("uses its own text where the server message does not fit", async () => {
    const answers: SignInOutcome[] = [
      { kind: "failed", reason: "unreachable", message: null },
      { kind: "failed", reason: "wrongCredentials", message: null },
      { kind: "failed", reason: "keyringUnavailable", message: "locked" },
    ];
    const adapter = { signIn: vi.fn(async () => answers.shift()!) } as unknown as DesktopAdapter;
    const controller = at(adapter);
    const keys: unknown[] = [];
    for (let i = 0; i < 3; i++) {
      fill(controller, "anna", "pw");
      await controller.submit();
      keys.push(controller.message);
    }
    expect(keys).toEqual([
      { key: "signin_error_unreachable" },
      { key: "signin_error_wrong_credentials" },
      { key: "signin_error_keyring_unavailable" },
    ]);
  });

  it("keeps the password when the instance cannot be reached", async () => {
    const adapter = {
      signIn: vi.fn(async (): Promise<SignInOutcome> => ({ kind: "failed", reason: "unreachable", message: null })),
    } as unknown as DesktopAdapter;
    const controller = at(adapter);
    fill(controller, "anna", "pw");
    await controller.submit();
    expect(controller.password).toBe("pw");
  });

  it("treats a failing adapter as a failed sign-in", async () => {
    const adapter = {
      signIn: vi.fn(async () => {
        throw new Error("ipc");
      }),
    } as unknown as DesktopAdapter;
    const controller = at(adapter);
    fill(controller, "anna", "pw");
    await controller.submit();
    expect(controller.busy).toBe(false);
    expect(controller.message).toEqual({ key: "signin_error_other" });
  });

  it("ignores an answer that arrives after cancel", async () => {
    let answer: (outcome: SignInOutcome) => void = () => {};
    const adapter = {
      signIn: vi.fn(() => new Promise<SignInOutcome>((resolve) => (answer = resolve))),
    } as unknown as DesktopAdapter;
    const signedIn = vi.fn();
    const controller = at(adapter, signedIn);
    fill(controller, "anna", "pw");

    const pending = controller.submit();
    expect(controller.busy).toBe(true);
    expect(controller.canSubmitPassword).toBe(false);
    controller.cancel();
    answer({ kind: "signedIn", account: { id: 1, kind: "paperlessAi", instanceUrl: URL, userId: "1", displayName: "Anna" }, added: true });
    await pending;

    expect(controller.busy).toBe(false);
    expect(signedIn).not.toHaveBeenCalled();
  });

  it("offers the API key when password sign-in is switched off", async () => {
    const { controller } = setup(new FakeDesktopAdapter({ passwordLoginDisabled: true }));
    expect(controller.offersApiKey).toBe(false);
    fill(controller, "anna", FAKE_PASSWORD);
    await controller.submit();

    expect(controller.message).toEqual({ text: PASSWORD_LOGIN_DISABLED_MESSAGE });
    expect(controller.offersApiKey).toBe(true);

    controller.useApiKey();
    expect(controller.step).toBe("apiKey");
    expect(controller.password).toBe("");
    expect(controller.message).toBeNull();
    expect(controller.offersApiKey).toBe(false);
  });

  it("signs in with a pasted API key", async () => {
    const { fake, controller, signedIn } = setup();
    controller.useApiKey();
    expect(controller.canSubmitApiKey).toBe(false);
    controller.apiKey = "  pai_demo_bob ";
    expect(controller.canSubmitApiKey).toBe(true);

    await controller.submit();

    expect(signedIn).toHaveBeenCalledWith(signedInAs({ id: 1, kind: "paperlessAi", instanceUrl: URL, userId: "2", displayName: "bob" }));
    expect(await fake.listAccounts()).toMatchObject([{ account: { userId: "2" } }]);
    expect(controller.apiKey).toBe("");
  });

  it("says when the API key is not valid and clears it", async () => {
    const { controller, signedIn } = setup();
    controller.useApiKey();
    controller.apiKey = "pai_wrong";
    await controller.submit();
    expect(controller.message).toEqual({ key: "signin_error_invalid_key" });
    expect(controller.apiKey).toBe("");
    expect(controller.step).toBe("apiKey");

    controller.apiKey = LEGACY_API_KEY;
    await controller.submit();
    expect(controller.message).toEqual({ key: "signin_error_not_personal_key" });
    expect(signedIn).not.toHaveBeenCalled();
  });

  it("goes back from the API key to the password", () => {
    const { controller } = setup();
    controller.useApiKey();
    controller.apiKey = "pai_x";
    controller.cancel();
    expect(controller.step).toBe("apiKey");
    controller.usePassword();
    expect(controller.step).toBe("password");
    expect(controller.apiKey).toBe("");
  });

  it("reports an Account that cannot be opened and leaves the form ready for the next sign-in", async () => {
    const { controller, signedIn } = setup();
    controller.setInstance(checked("https://broken.example"));
    fill(controller, "anna", FAKE_PASSWORD);
    await controller.submit();

    expect(signedIn).toHaveBeenCalledWith({
      kind: "unavailable",
      account: { id: 1, kind: "paperlessAi", instanceUrl: "https://broken.example", userId: "1", displayName: "Anna" },
      added: true,
    });
    expect(controller.step).toBe("password");
    expect(controller.password).toBe("");
    expect(controller.username).toBe("anna");
  });
});

describe("SignInController and the checked Instance", () => {
  it("goes back to the password when the pasted credential does not fit the Instance", () => {
    const controller = new SignInController(new FakeDesktopAdapter());
    expect(controller.step).toBe("password");
    controller.setInstance(checked("https://ngx3.example", "paperlessNgx"));
    expect(controller.step).toBe("password");
    controller.useApiToken();
    expect(controller.canSubmit).toBe(false);
    controller.apiToken = "ngx_demo_anna";
    expect(controller.canSubmit).toBe(true);

    controller.setInstance(checked(URL));
    expect(controller.step).toBe("password");
    controller.useApiKey();
    expect(controller.step).toBe("apiKey");
    controller.setInstance(checked("https://ngx3.example", "paperlessNgx"));
    expect(controller.step).toBe("password");
  });

  it("sends nothing before an address was checked", async () => {
    const fake = new FakeDesktopAdapter();
    const signedIn = vi.fn();
    const controller = new SignInController(fake, signedIn);
    fill(controller, "anna", FAKE_PASSWORD);
    await controller.submit();
    controller.useApiKey();
    controller.apiKey = "pai_demo_bob";
    await controller.submit();
    expect(controller.busy).toBe(false);
    expect(signedIn).not.toHaveBeenCalled();
    expect(await fake.listAccounts()).toEqual([]);
  });

  it("leaves the code step when the checked address changes or is discarded", async () => {
    const { controller } = setup();
    fill(controller, "bob", FAKE_PASSWORD);
    await controller.submit();
    expect(controller.step).toBe("code");

    controller.setInstance(checked(URL));
    expect(controller.step).toBe("code");

    controller.setInstance(null);
    expect(controller.step).toBe("password");
    expect(controller.password).toBe("");
  });

  it("forgets a refusal when the checked address changes or is discarded", async () => {
    const { controller } = setup();
    controller.useApiKey();
    controller.apiKey = "pai_wrong";
    await controller.submit();
    expect(controller.message).toEqual({ key: "signin_error_invalid_key" });

    // The same address checked again keeps the refusal.
    controller.setInstance(checked(URL));
    expect(controller.message).not.toBeNull();

    controller.setInstance(checked("https://other.example"));
    expect(controller.message).toBeNull();
    expect(controller.step).toBe("apiKey");

    controller.setInstance(checked("https://ngx3.example", "paperlessNgx"));
    controller.useApiToken();
    controller.apiToken = "wrong";
    await controller.submit();
    expect(controller.message).toEqual({ key: "signin_error_invalid_token" });
    controller.setInstance(null);
    expect(controller.message).toBeNull();
  });

  it("drops an answer for the address that was checked before", async () => {
    let answer: (outcome: SignInOutcome) => void = () => {};
    const adapter = {
      signIn: vi.fn(() => new Promise<SignInOutcome>((resolve) => (answer = resolve))),
    } as unknown as DesktopAdapter;
    const signedIn = vi.fn();
    const controller = at(adapter, signedIn);
    fill(controller, "anna", "pw");

    const pending = controller.submit();
    controller.setInstance(checked("https://other.example"));
    answer({ kind: "signedIn", account: { id: 1, kind: "paperlessAi", instanceUrl: URL, userId: "1", displayName: "Anna" }, added: true });
    await pending;

    expect(controller.busy).toBe(false);
    expect(signedIn).not.toHaveBeenCalled();
  });
});

describe("SignInController with single sign-on", () => {
  const SSO_URL = "https://appsso.example.com";

  function offered(passwordSignIn = true, url = SSO_URL): ConnectedInstance {
    return { ...checked(url), passwordSignIn, singleSignOn: "offered" };
  }

  function waiting(fake = new FakeDesktopAdapter()) {
    const context = setup(fake);
    context.controller.setInstance(offered());
    context.controller.deviceName = "pc";
    const done = context.controller.signInWithBrowser();
    return { ...context, done };
  }

  it("waits for the browser and signs in with what it brings", async () => {
    const { fake, controller, signedIn, done } = waiting();
    expect(controller.step).toBe("browser");
    expect(controller.waitsForBrowser).toBe(true);
    // Nothing may discard it from outside.
    expect(controller.busy).toBe(true);

    fake.returnFromBrowser();
    await done;
    expect(signedIn).toHaveBeenCalledOnce();
    expect(fake.deviceNames).toEqual(["pc"]);
    expect(controller.step).toBe("password");
    expect(controller.busy).toBe(false);
  });

  it("signs in only where the app offers it", async () => {
    const { fake, controller } = setup();
    const wait = vi.spyOn(fake, "waitForSingleSignOn");
    for (const singleSignOn of ["notOffered", "needsHttps"] as const) {
      controller.setInstance({ ...checked(URL), passwordSignIn: false, singleSignOn });
      expect(controller.ssoOnly).toBe(false);
      await controller.signInWithBrowser();
    }
    expect(wait).not.toHaveBeenCalled();
    controller.setInstance(offered(false));
    expect(controller.ssoOnly).toBe(true);
  });

  it("stops waiting, and a later return changes nothing", async () => {
    const { fake, controller, signedIn, done } = waiting();
    controller.stopWaiting();
    expect(controller.step).toBe("password");
    expect(controller.busy).toBe(false);
    fake.returnFromBrowser();
    await done;
    expect(signedIn).not.toHaveBeenCalled();
    expect(controller.message).toBeNull();
  });

  it("stops waiting when the form starts afresh or the address changes", () => {
    for (const leave of [
      (controller: SignInController) => controller.reset(),
      (controller: SignInController) => controller.setInstance(null),
    ]) {
      const { fake, controller } = waiting();
      const stop = vi.spyOn(fake, "stopSingleSignOn");
      leave(controller);
      expect(stop).toHaveBeenCalledOnce();
      expect(controller.step).toBe("password");
      expect(controller.busy).toBe(false);
    }
  });

  it("cannot be stopped once the browser is back", async () => {
    const { fake, controller, signedIn, done } = waiting();
    const answer = fake.holdNext("finishSingleSignOn");
    fake.returnFromBrowser();
    await vi.waitFor(() => expect(controller.finishing).toBe(true));
    controller.stopWaiting();
    expect(controller.step).toBe("browser");
    answer();
    await done;
    expect(signedIn).toHaveBeenCalledOnce();
    expect(controller.finishing).toBe(false);
  });

  it("has a message for every way it can fail", async () => {
    const message = "This account is disabled";
    for (const [reason, text, expected] of [
      ["ssoCancelled", null, { key: "signin_error_sso_cancelled" }],
      ["ssoRefused", message, { key: "signin_error_sso_refused", values: { reason: message } }],
      ["ssoRefused", null, { key: "signin_error_forbidden" }],
      ["ssoProviderUnreachable", null, { key: "signin_error_sso_provider" }],
      ["browserUnavailable", null, { key: "signin_error_sso_browser" }],
    ] as const) {
      const { fake, controller, done } = waiting();
      await controller.load();
      fake.returnFromBrowser({ kind: "failed", reason, message: text });
      await done;
      expect(controller.step).toBe("password");
      expect(controller.busy).toBe(false);
      expect(controller.message).toEqual(expected);
      expect(controller.showsReturnAddress).toBe(reason === "ssoRefused");
      expect(controller.offersApiKey).toBe(reason === "browserUnavailable");
    }
  });

  it("says when the code has expired", async () => {
    const { fake, controller } = setup();
    controller.setInstance(offered(true, "https://appsso-late.example.com"));
    const done = controller.signInWithBrowser();
    fake.returnFromBrowser();
    await done;
    expect(controller.message).toEqual({ key: "signin_error_sso_expired" });
    expect(controller.finishing).toBe(false);
  });

  it("opens the browser again and says when that fails", async () => {
    const { fake, controller } = waiting();
    await controller.openBrowserAgain();
    expect(controller.message).toBeNull();
    fake.failNext("openSingleSignOnAgain");
    await controller.openBrowserAgain();
    expect(controller.message).toEqual({ key: "signin_error_sso_browser" });
    expect(controller.waitsForBrowser).toBe(true);
  });

  it("asks when another user signs in to the Account again", async () => {
    const { fake, controller, signedIn } = setup();
    controller.setInstance(offered());
    controller.useApiKey();
    controller.apiKey = "pai_demo_bob";
    await controller.submit();
    const bob = signedIn.mock.calls[0][0].account;

    controller.reset(bob.id);
    const done = controller.signInWithBrowser();
    fake.returnFromBrowser();
    await done;
    expect(controller.otherUser).toEqual({ displayName: "Anna", existing: null });
    expect(signedIn).toHaveBeenCalledOnce();
  });
});

describe("SignInController with single sign-on to Paperless-ngx", () => {
  function ngx(host = "ngx-sso.example.com"): ConnectedInstance {
    const providers = [{ id: "authentik", name: "Authentik" }];
    return { ...checked(`https://${host}`, "paperlessNgx"), singleSignOn: "offered", providers };
  }

  /** Signs in at the provider; the browser returns at once. */
  async function signInAt(host?: string, answer?: BrowserAnswer) {
    const context = setup();
    await context.controller.load();
    context.controller.setInstance(ngx(host));
    await context.controller.signInWithBrowser("authentik");
    const done = context.controller.continueInBrowser();
    context.fake.returnFromBrowser(answer);
    await done;
    return context;
  }

  it("signs in at the chosen provider and keeps the password form", async () => {
    const { fake, controller, signedIn } = setup();
    const wait = vi.spyOn(fake, "waitForSingleSignOn");
    controller.setInstance(ngx());
    expect(controller.ssoOnly).toBe(false);
    await controller.signInWithBrowser("authentik");
    const done = controller.continueInBrowser();
    fake.returnFromBrowser();
    await done;
    expect(wait).toHaveBeenCalledWith(expect.objectContaining({ provider: "authentik" }));
    expect(signedIn.mock.calls[0][0].account.kind).toBe("paperlessNgx");
  });

  it("opens the browser only once the user has confirmed the servers of the provider", async () => {
    const { fake, controller, signedIn } = setup();
    await controller.load();
    const open = vi.spyOn(fake, "continueSingleSignOn");
    controller.setInstance(ngx());
    await controller.signInWithBrowser("authentik");
    expect(controller.providerHosts).toEqual(["auth.example.com"]);
    expect(controller.step).toBe("browser");
    expect(controller.busy).toBe(true);
    expect(controller.showsReturnAddress).toBe(false);
    expect(open).not.toHaveBeenCalled();

    const done = controller.continueInBrowser();
    expect(controller.providerHosts).toBeNull();
    expect(controller.showsReturnAddress).toBe(true);
    // A second click changes nothing.
    await controller.continueInBrowser();
    expect(open).toHaveBeenCalledOnce();
    fake.returnFromBrowser();
    await done;
    expect(signedIn).toHaveBeenCalledOnce();
  });

  it("forgets the sign-in when the user does not know the provider", async () => {
    const { fake, controller, signedIn } = setup();
    controller.setInstance(ngx());
    await controller.signInWithBrowser("authentik");
    const stop = vi.spyOn(fake, "stopSingleSignOn");
    controller.stopWaiting();
    expect(stop).toHaveBeenCalledOnce();
    expect(controller.providerHosts).toBeNull();
    expect(controller.step).toBe("password");
    expect(controller.busy).toBe(false);
    expect(await fake.continueSingleSignOn()).toEqual({ kind: "stopped" });
    expect(signedIn).not.toHaveBeenCalled();
  });

  it("asks for the two-factor code, and a wrong one can be corrected", async () => {
    const { fake, controller, signedIn } = await signInAt("ngx-sso-mfa.example.com");
    const password = vi.spyOn(fake, "signInWithNgxPassword");
    expect(controller.step).toBe("code");
    expect(controller.busy).toBe(false);

    controller.code = "999999";
    await controller.submit();
    expect(controller.message).toEqual({ key: "signin_error_wrong_code" });
    expect(controller.step).toBe("code");
    expect(controller.code).toBe("");

    controller.code = "123456";
    await controller.submit();
    expect(signedIn).toHaveBeenCalledOnce();
    expect(password).not.toHaveBeenCalled();
  });

  it("starts over when the sign-in no longer waits for the code", async () => {
    const { controller, signedIn } = await signInAt("ngx-sso-mfa.example.com");
    controller.code = "000000";
    await controller.submit();
    expect(controller.step).toBe("password");
    expect(controller.message).toEqual({ key: "signin_error_sso_expired" });
    expect(signedIn).not.toHaveBeenCalled();
  });

  it("sends the code of a password sign-in with the password after a single sign-on was left", async () => {
    const { controller, signedIn } = await signInAt("ngx-sso-mfa.example.com");
    controller.backToPassword();
    controller.username = "bob";
    controller.password = "correct horse";
    await controller.submit();
    controller.code = "123456";
    await controller.submit();
    expect(signedIn).toHaveBeenCalledOnce();
  });

  it("has a message for every way it can fail, and offers the API Token", async () => {
    const reasonText = "Not in the group";
    for (const [reason, message, expected, address, token] of [
      ["ssoCancelled", null, { key: "signin_error_sso_cancelled" }, false, false],
      ["ssoProviderUnreachable", null, { key: "signin_error_sso_provider_ngx" }, false, true],
      [
        "ssoProviderRefused",
        reasonText,
        { key: "signin_error_sso_provider_refused", values: { reason: reasonText } },
        true,
        true,
      ],
      ["ssoTokenRefused", null, { key: "signin_error_sso_token_refused" }, true, true],
      ["ssoNoAccount", null, { key: "signin_error_sso_no_account" }, false, true],
      ["browserUnavailable", null, { key: "signin_error_sso_browser_ngx" }, false, true],
    ] as const) {
      const { controller } = await signInAt(undefined, { kind: "failed", reason, message });
      expect(controller.message).toEqual(expected);
      expect(controller.showsReturnAddress).toBe(address);
      expect(controller.offersApiToken).toBe(token);
      expect(controller.offersApiKey).toBe(false);
    }
  });
});
