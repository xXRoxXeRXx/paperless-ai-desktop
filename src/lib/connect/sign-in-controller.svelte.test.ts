import { describe, expect, it, vi } from "vitest";
import type { Account, DesktopAdapter, SignInOutcome } from "../tauri/desktop-adapter";
import {
  FAKE_PASSWORD,
  FakeDesktopAdapter,
  LEGACY_API_KEY,
  PASSWORD_LOGIN_DISABLED_MESSAGE,
} from "../tauri/fake-desktop-adapter";
import { SignInController, type SignedIn } from "./sign-in-controller.svelte";

const signedInAs = (account: Account): SignedIn => ({ kind: "signedIn", account });

const URL = "https://paperless.example.com";

function setup(fake = new FakeDesktopAdapter()) {
  const signedIn = vi.fn<(status: SignedIn) => void>();
  const controller = new SignInController(fake, signedIn);
  return { fake, controller, signedIn };
}

function fill(controller: SignInController, username: string, password: string) {
  controller.username = username;
  controller.password = password;
}

describe("SignInController with an API Token", () => {
  it("signs in to Paperless-ngx and forgets the token", async () => {
    const { controller, signedIn } = setup();
    expect(controller.canSubmitApiToken).toBe(false);
    controller.apiToken = "ngx_demo_anna";
    await controller.submitApiToken("https://ngx3.example");
    expect(signedIn).toHaveBeenCalledWith(
      signedInAs({ kind: "paperlessNgx", instanceUrl: "https://ngx3.example", userId: "3", displayName: "Anna Muster" }),
    );
    expect(controller.apiToken).toBe("");
  });

  it("names the refusal, with the version or host it found", async () => {
    const { controller, signedIn } = setup();
    controller.apiToken = "wrong";
    await controller.submitApiToken("https://ngx3.example");
    expect(controller.message).toEqual({ key: "signin_error_invalid_token" });

    controller.apiToken = "ngx_demo_anna";
    await controller.submitApiToken("https://ngxold.example");
    expect(controller.message).toEqual({ key: "signin_error_ngx_version_too_old", values: { found: "2.15.3" } });

    await controller.submitApiToken("https://ngx-badhost.example");
    expect(controller.message).toEqual({
      key: "signin_error_host_not_allowed",
      values: { host: "ngx-badhost.example" },
    });
    expect(signedIn).not.toHaveBeenCalled();
    expect(controller.apiToken).toBe("ngx_demo_anna");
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

    await controller.submitPassword(URL);

    const account = { kind: "paperlessAi" as const, instanceUrl: URL, userId: "1", displayName: "Anna" };
    expect(signedIn).toHaveBeenCalledWith({ kind: "signedIn", account });
    expect(fake.state.account).toEqual(account);
    expect(fake.deviceNames).toEqual(["Paperless-AI Desktop (fake-pc)"]);
    expect(controller.password).toBe("");
    expect(controller.failure).toBeNull();
  });

  it("shows the server message on a wrong password and clears the password", async () => {
    const { controller, signedIn } = setup();
    fill(controller, "anna", "wrong");

    await controller.submitPassword(URL);

    expect(controller.message).toEqual({ text: "Invalid username or password" });
    expect(controller.password).toBe("");
    expect(controller.username).toBe("anna");
    expect(controller.step).toBe("password");
    expect(signedIn).not.toHaveBeenCalled();
  });

  it("asks for the two-factor code and signs in with it", async () => {
    const { fake, controller, signedIn } = setup();
    fill(controller, "bob", FAKE_PASSWORD);

    await controller.submitPassword(URL);
    expect(controller.step).toBe("code");
    expect(signedIn).not.toHaveBeenCalled();
    expect(controller.canSubmitCode).toBe(false);

    controller.code = "111111";
    await controller.submitCode();
    expect(controller.step).toBe("code");
    expect(controller.message).toEqual({ text: "Wrong code" });
    expect(controller.code).toBe("");

    controller.code = "123456";
    await controller.submitCode();
    expect(signedIn).toHaveBeenCalledWith(signedInAs({ kind: "paperlessAi", instanceUrl: URL, userId: "2", displayName: "bob" }));
    expect(fake.deviceNames).toHaveLength(3);
  });

  it("returns to the password step with a message when the ticket expired", async () => {
    const { fake, controller, signedIn } = setup();
    fill(controller, "bob", FAKE_PASSWORD);
    await controller.submitPassword(URL);
    fake.expireTickets();

    controller.code = "123456";
    await controller.submitCode();

    expect(controller.step).toBe("password");
    expect(controller.password).toBe("");
    expect(controller.code).toBe("");
    expect(controller.message).toEqual({ key: "signin_error_ticket_expired" });
    expect(signedIn).not.toHaveBeenCalled();
  });

  it("goes back to the password step on request", async () => {
    const { controller } = setup();
    fill(controller, "bob", FAKE_PASSWORD);
    await controller.submitPassword(URL);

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
    const controller = new SignInController(adapter);
    const keys: unknown[] = [];
    for (let i = 0; i < 3; i++) {
      fill(controller, "anna", "pw");
      await controller.submitPassword(URL);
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
    const controller = new SignInController(adapter);
    fill(controller, "anna", "pw");
    await controller.submitPassword(URL);
    expect(controller.password).toBe("pw");
  });

  it("treats a failing adapter as a failed sign-in", async () => {
    const adapter = {
      signIn: vi.fn(async () => {
        throw new Error("ipc");
      }),
    } as unknown as DesktopAdapter;
    const controller = new SignInController(adapter);
    fill(controller, "anna", "pw");
    await controller.submitPassword(URL);
    expect(controller.busy).toBe(false);
    expect(controller.message).toEqual({ key: "signin_error_other" });
  });

  it("ignores an answer that arrives after cancel", async () => {
    let answer: (outcome: SignInOutcome) => void = () => {};
    const adapter = {
      signIn: vi.fn(() => new Promise<SignInOutcome>((resolve) => (answer = resolve))),
    } as unknown as DesktopAdapter;
    const signedIn = vi.fn();
    const controller = new SignInController(adapter, signedIn);
    fill(controller, "anna", "pw");

    const pending = controller.submitPassword(URL);
    expect(controller.busy).toBe(true);
    expect(controller.canSubmitPassword).toBe(false);
    controller.cancel();
    answer({ kind: "signedIn", account: { kind: "paperlessAi", instanceUrl: URL, userId: "1", displayName: "Anna" } });
    await pending;

    expect(controller.busy).toBe(false);
    expect(signedIn).not.toHaveBeenCalled();
  });

  it("offers the API key when password sign-in is switched off", async () => {
    const { controller } = setup(new FakeDesktopAdapter({ passwordLoginDisabled: true }));
    expect(controller.offersApiKey).toBe(false);
    fill(controller, "anna", FAKE_PASSWORD);
    await controller.submitPassword(URL);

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

    await controller.submitApiKey(URL);

    expect(signedIn).toHaveBeenCalledWith(signedInAs({ kind: "paperlessAi", instanceUrl: URL, userId: "2", displayName: "bob" }));
    expect(fake.state.account?.userId).toBe("2");
    expect(controller.apiKey).toBe("");
  });

  it("says when the API key is not valid and clears it", async () => {
    const { controller, signedIn } = setup();
    controller.useApiKey();
    controller.apiKey = "pai_wrong";
    await controller.submitApiKey(URL);
    expect(controller.message).toEqual({ key: "signin_error_invalid_key" });
    expect(controller.apiKey).toBe("");
    expect(controller.step).toBe("apiKey");

    controller.apiKey = LEGACY_API_KEY;
    await controller.submitApiKey(URL);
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

  it("reports a different Account and leaves the form ready for the next sign-in", async () => {
    const fake = new FakeDesktopAdapter({ binding: { instanceUrl: URL, userId: "1" } });
    const { controller, signedIn } = setup(fake);
    fill(controller, "bob", FAKE_PASSWORD);
    await controller.submitPassword(URL);
    controller.code = "123456";
    await controller.submitCode();

    expect(signedIn).toHaveBeenCalledWith({
      kind: "accountChanged",
      account: { kind: "paperlessAi", instanceUrl: URL, userId: "2", displayName: "bob" },
    });
    expect(controller.step).toBe("password");
    expect(controller.password).toBe("");
    expect(controller.username).toBe("bob");
  });
});
