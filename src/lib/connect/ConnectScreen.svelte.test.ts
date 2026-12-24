import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { beforeEach, describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import type { InstanceCheck } from "../tauri/desktop-adapter";
import { FAKE_PASSWORD, FakeDesktopAdapter, PASSWORD_LOGIN_DISABLED_MESSAGE } from "../tauri/fake-desktop-adapter";
import ConnectScreen from "./ConnectScreen.svelte";
import { ConnectController } from "./connect-controller.svelte";
import { SignInController } from "./sign-in-controller.svelte";

function setup(instances: Record<string, InstanceCheck> = {}) {
  const fake = new FakeDesktopAdapter({ instances });
  const signedIn = vi.fn();
  const signIn = new SignInController(fake, signedIn);
  // Wired as in +page.svelte: each check result reaches the sign-in form.
  const controller = new ConnectController(fake, (instance) => signIn.setInstance(instance));
  render(ConnectScreen, { controller, signIn });
  return { controller, signIn, signedIn, fake };
}

async function enterCredentials(username: string, password: string) {
  await fireEvent.input(screen.getByLabelText(en.signin_username), { target: { value: username } });
  await fireEvent.input(screen.getByLabelText(en.signin_password), { target: { value: password } });
  await fireEvent.click(screen.getByRole("button", { name: en.signin_submit }));
}

async function checkAddress(address: string) {
  await fireEvent.input(screen.getByLabelText(en.connect_url_label), { target: { value: address } });
  await fireEvent.click(screen.getByRole("button", { name: en.connect_check }));
  await screen.findByTestId("connect-message");
}

describe("ConnectScreen", () => {
  beforeEach(async () => {
    await locale.set("en");
  });

  it("keeps the sign-in form disabled until a check succeeds", async () => {
    setup();
    expect(screen.getByTestId("sign-in-form")).toBeDisabled();
    expect(screen.getByRole("button", { name: en.connect_check })).toBeDisabled();
    expect(screen.getByText(en.signin_check_first)).toBeInTheDocument();

    await checkAddress("paperless.example.com");

    expect(screen.getByText(en.connect_connected_builtin)).toBeInTheDocument();
    expect(screen.getByTestId("sign-in-form")).toBeEnabled();
    expect(screen.queryByText(en.signin_check_first)).not.toBeInTheDocument();
    expect(screen.queryByTestId("not-encrypted")).not.toBeInTheDocument();
  });

  it("shows the version and the not-encrypted note for a local http address", async () => {
    setup({
      "http://nas.local:3000": {
        kind: "connected",
        url: "http://nas.local:3000",
        instanceKind: "paperlessAi",
        encrypted: false,
        version: "4.9.1",
      },
    });
    await checkAddress("http://nas.local:3000/");

    expect(screen.getByText(en.connect_connected_builtin)).toBeInTheDocument();
    expect(screen.getByText("Paperless-AI 4.9.1 · http://nas.local:3000")).toBeInTheDocument();
    expect(screen.getByTestId("not-encrypted")).toHaveTextContent(en.connect_not_encrypted);
  });

  it("asks for the Paperless-ngx password first and reaches the API token and back", async () => {
    setup();
    await checkAddress("ngx3.example");

    expect(screen.getByText(en.connect_connected_ngx)).toBeInTheDocument();
    expect(screen.getByText(`${en.connect_ngx_version_later} · https://ngx3.example`)).toBeInTheDocument();
    const form = screen.getByTestId("sign-in-form");
    expect(form).toBeEnabled();
    expect(within(form).getByLabelText(en.signin_password)).toHaveAccessibleDescription(en.signin_password_ngx_hint);
    expect(within(form).queryByLabelText(en.signin_device_name)).not.toBeInTheDocument();
    expect(within(form).queryByText(en.signin_use_api_key)).not.toBeInTheDocument();
    expect(within(form).getAllByRole("button", { name: en.signin_submit })).toHaveLength(1);

    await fireEvent.click(within(form).getByRole("button", { name: en.signin_use_api_token }));
    expect(within(form).getByText(en.signin_api_token_hint)).toBeInTheDocument();
    expect(within(form).getByLabelText(en.signin_api_token)).toHaveFocus();
    expect(within(form).queryByLabelText(en.signin_password)).not.toBeInTheDocument();
    await fireEvent.click(within(form).getByRole("button", { name: en.signin_use_password }));
    expect(within(form).getByLabelText(en.signin_password)).toBeInTheDocument();
  });

  it("signs in to Paperless-ngx with password and two-factor code", async () => {
    const { signedIn } = setup();
    await checkAddress("ngx3.example");
    await enterCredentials("bob", "wrong");
    const message = await screen.findByTestId("sign-in-message");
    expect(message).toHaveTextContent(en.signin_error_wrong_credentials_ngx);
    expect(within(message).getByRole("button", { name: en.signin_use_api_token })).toBeInTheDocument();

    await enterCredentials("bob", FAKE_PASSWORD);
    await fireEvent.input(await screen.findByLabelText(en.signin_code), { target: { value: "123456" } });
    await fireEvent.click(screen.getByRole("button", { name: en.signin_code_submit }));
    await vi.waitFor(() => expect(signedIn).toHaveBeenCalledOnce());
    expect(signedIn.mock.calls[0][0]).toMatchObject({ account: { kind: "paperlessNgx", userId: "4" } });
  });

  it("signs in to Paperless-ngx with the API token and shows a refused token", async () => {
    const { signedIn } = setup();
    await checkAddress("ngx3.example");
    await fireEvent.click(screen.getByRole("button", { name: en.signin_use_api_token }));
    const submit = screen.getByRole("button", { name: en.signin_submit });
    expect(submit).toBeDisabled();

    await fireEvent.input(screen.getByLabelText(en.signin_api_token), { target: { value: "wrong" } });
    await fireEvent.click(submit);
    expect(await screen.findByTestId("sign-in-message")).toHaveTextContent(en.signin_error_invalid_token);

    await fireEvent.input(screen.getByLabelText(en.signin_api_token), { target: { value: "ngx_demo_anna" } });
    await fireEvent.click(screen.getByRole("button", { name: en.signin_submit }));
    await vi.waitFor(() => expect(signedIn).toHaveBeenCalledOnce());
    expect(signedIn.mock.calls[0][0]).toMatchObject({ kind: "signedIn", account: { kind: "paperlessNgx" } });
  });

  it("names a too old Paperless-ngx in German", async () => {
    await locale.set("de");
    setup();
    await fireEvent.input(screen.getByLabelText(de.connect_url_label), { target: { value: "ngxold.example" } });
    await fireEvent.click(screen.getByRole("button", { name: de.connect_check }));
    await screen.findByTestId("connect-message");
    await fireEvent.click(screen.getByRole("button", { name: de.signin_use_api_token }));
    await fireEvent.input(screen.getByLabelText(de.signin_api_token), { target: { value: "ngx_demo_anna" } });
    await fireEvent.click(screen.getByRole("button", { name: de.signin_submit }));
    expect(await screen.findByTestId("sign-in-message")).toHaveTextContent(
      "Paperless-ngx 2.16 oder neuer ist erforderlich (gefunden: 2.15.3).",
    );
  });

  it("points Companion Mode to Paperless-ngx without offering sign-in", async () => {
    setup({ "https://companion.example": { kind: "companionMode" } });
    await checkAddress("companion.example");

    const message = screen.getByTestId("connect-message");
    expect(message).toHaveTextContent(en.connect_companion_mode);
    expect(message).toHaveClass("alert-warn");
    expect(screen.getByTestId("sign-in-form")).toBeDisabled();
  });

  it.each<[InstanceCheck, string]>([
    [{ kind: "versionTooOld", found: "4.8.2" }, "Paperless-AI 4.9.0 or newer is required (found 4.8.2)"],
    [{ kind: "archiveNotSetUp" }, en.connect_archive_not_set_up],
    [
      { kind: "hostNotAllowed", host: "nas.example" },
      "Paperless-ngx refuses the host name nas.example. Add it to PAPERLESS_ALLOWED_HOSTS in your Paperless-ngx configuration.",
    ],
    [{ kind: "httpRefused" }, en.connect_http_refused],
    [{ kind: "notFound" }, en.connect_not_found],
  ])("shows the message for %o and keeps sign-in disabled", async (answer, text) => {
    setup({ "https://nas.example": answer });
    await checkAddress("nas.example");

    expect(screen.getByTestId("connect-message")).toHaveTextContent(text);
    expect(screen.getByTestId("sign-in-form")).toBeDisabled();
  });

  it("disables sign-in again when the address changes", async () => {
    setup();
    await checkAddress("paperless.example.com");
    expect(screen.getByTestId("sign-in-form")).toBeEnabled();

    await fireEvent.input(screen.getByLabelText(en.connect_url_label), { target: { value: "paperless.example.org" } });

    expect(screen.getByTestId("sign-in-form")).toBeDisabled();
    expect(screen.queryByTestId("connect-message")).not.toBeInTheDocument();
  });

  it("signs in with username and password", async () => {
    const { signIn, signedIn } = setup();
    await signIn.load();
    await checkAddress("paperless.example.com");
    expect(screen.getByLabelText(en.signin_device_name)).toHaveValue("Paperless-AI Desktop (fake-pc)");
    expect(screen.getByLabelText(en.signin_device_name)).toHaveAttribute("maxlength", "60");

    await enterCredentials("anna", FAKE_PASSWORD);

    await vi.waitFor(() =>
      expect(signedIn).toHaveBeenCalledWith({
        kind: "signedIn",
        account: { id: 1, kind: "paperlessAi", instanceUrl: "https://paperless.example.com", userId: "1", displayName: "Anna", name: "Anna" },
        added: true,
      }),
    );
  });

  it("shows the server message and clears the password on a wrong password", async () => {
    setup();
    await checkAddress("paperless.example.com");
    await enterCredentials("anna", "wrong");

    expect(await screen.findByTestId("sign-in-message")).toHaveTextContent("Invalid username or password");
    expect(screen.getByLabelText(en.signin_password)).toHaveValue("");
  });

  it("walks through the two-factor step", async () => {
    const { signedIn, fake } = setup();
    await checkAddress("paperless.example.com");
    await enterCredentials("bob", FAKE_PASSWORD);

    const code = await screen.findByLabelText(en.signin_code);
    expect(screen.getByText(en.signin_code_heading)).toBeInTheDocument();
    expect(code).toHaveFocus();
    expect(screen.queryByLabelText(en.signin_password)).not.toBeInTheDocument();

    fake.expireTickets();
    await fireEvent.input(code, { target: { value: "123456" } });
    await fireEvent.click(screen.getByRole("button", { name: en.signin_code_submit }));
    expect(await screen.findByTestId("sign-in-message")).toHaveTextContent(en.signin_error_ticket_expired);
    expect(screen.getByLabelText(en.signin_password)).toHaveValue("");

    await enterCredentials("bob", FAKE_PASSWORD);
    await fireEvent.input(await screen.findByLabelText(en.signin_code), { target: { value: "123456" } });
    await fireEvent.click(screen.getByRole("button", { name: en.signin_code_submit }));
    await vi.waitFor(() => expect(signedIn).toHaveBeenCalledOnce());
  });

  it("lets nothing discard a sign-in that is still running", async () => {
    const { fake, signedIn } = setup();
    await checkAddress("paperless.example.com");
    const answer = fake.holdNext("signIn");
    await enterCredentials("anna", FAKE_PASSWORD);
    expect(screen.getByLabelText(en.connect_url_label)).toBeDisabled();
    expect(screen.getByRole("button", { name: en.connect_check })).toBeDisabled();
    expect(screen.getByRole("button", { name: en.signin_use_api_key })).toBeDisabled();

    answer();
    await vi.waitFor(() => expect(signedIn).toHaveBeenCalledOnce());
    expect(screen.getByLabelText(en.connect_url_label)).toBeEnabled();
  });

  it("leaves the code step when the address changes", async () => {
    setup();
    await checkAddress("paperless.example.com");
    await enterCredentials("bob", FAKE_PASSWORD);
    await screen.findByLabelText(en.signin_code);

    await fireEvent.input(screen.getByLabelText(en.connect_url_label), { target: { value: "paperless.example.org" } });

    expect(screen.queryByLabelText(en.signin_code)).not.toBeInTheDocument();
    expect(screen.getByLabelText(en.signin_password)).toBeInTheDocument();
  });

  it("offers an API key when password sign-in is switched off", async () => {
    const { signedIn } = setup();
    await checkAddress("sso.example.com");
    await enterCredentials("anna", FAKE_PASSWORD);

    const message = await screen.findByTestId("sign-in-message");
    expect(message).toHaveTextContent(PASSWORD_LOGIN_DISABLED_MESSAGE);
    await fireEvent.click(within(message).getByRole("button", { name: en.signin_use_api_key }));

    const key = screen.getByLabelText(en.signin_api_key);
    expect(key).toHaveFocus();
    expect(screen.getByText(en.signin_api_key_heading)).toBeInTheDocument();
    expect(screen.queryByLabelText(en.signin_password)).not.toBeInTheDocument();

    await fireEvent.input(key, { target: { value: "pai_nope" } });
    await fireEvent.click(screen.getByRole("button", { name: en.signin_submit }));
    expect(await screen.findByTestId("sign-in-message")).toHaveTextContent(en.signin_error_invalid_key);

    await fireEvent.input(screen.getByLabelText(en.signin_api_key), { target: { value: "pai_demo_anna" } });
    await fireEvent.click(screen.getByRole("button", { name: en.signin_submit }));
    await vi.waitFor(() => expect(signedIn).toHaveBeenCalledWith(expect.objectContaining({ account: expect.objectContaining({ displayName: "Anna" }) })));
  });

  it("reaches the API key from the link under the form and back", async () => {
    setup();
    await checkAddress("paperless.example.com");
    await fireEvent.click(screen.getByRole("button", { name: en.signin_use_api_key }));
    expect(screen.getByLabelText(en.signin_api_key)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: en.signin_use_password }));
    expect(screen.getByLabelText(en.signin_password)).toBeInTheDocument();
  });

  it("speaks German", async () => {
    await locale.set("de");
    setup();
    await fireEvent.input(screen.getByLabelText(de.connect_url_label), { target: { value: "old.example" } });
    await fireEvent.click(screen.getByRole("button", { name: de.connect_check }));

    expect(await screen.findByTestId("connect-message")).toHaveTextContent(
      "Paperless-AI 4.9.0 oder neuer ist erforderlich (gefunden: 4.8.2)",
    );
    expect(screen.getByText(de.connect_title)).toBeInTheDocument();
  });
});
