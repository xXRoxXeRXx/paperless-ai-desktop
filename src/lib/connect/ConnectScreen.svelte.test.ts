import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import type { InstanceCheck } from "../tauri/desktop-adapter";
import { FAKE_PASSWORD, FakeDesktopAdapter, PASSWORD_LOGIN_DISABLED_MESSAGE } from "../tauri/fake-desktop-adapter";
import ConnectScreen from "./ConnectScreen.svelte";
import { ConnectController } from "./connect-controller.svelte";
import { SignInController } from "./sign-in-controller.svelte";

function setup(instances: Record<string, InstanceCheck> = {}, onCancel?: () => void) {
  const fake = new FakeDesktopAdapter({ instances });
  const signedIn = vi.fn();
  const signIn = new SignInController(fake, signedIn);
  // Wired as in +page.svelte: each check result reaches the sign-in form.
  const controller = new ConnectController(fake, (instance, options) => signIn.setInstance(instance, options));
  render(ConnectScreen, { controller, signIn, onCancel });
  return { controller, signIn, signedIn, fake };
}

async function enterCredentials(username: string, password: string) {
  await fireEvent.input(screen.getByLabelText(en.signin_username), { target: { value: username } });
  await fireEvent.input(screen.getByLabelText(en.signin_password), { target: { value: password } });
  await fireEvent.click(screen.getByRole("button", { name: en.signin_submit }));
}

async function checkAddress(address: string) {
  await fireEvent.input(screen.getByLabelText(en.connect_url_label), { target: { value: address } });
  await fireEvent.click(screen.getByRole("button", { name: en.connect_continue }));
  await vi.waitFor(() => expect(screen.queryByText(en.connect_checking)).not.toBeInTheDocument());
}

const openOptions = () => fireEvent.click(screen.getByRole("button", { name: en.signin_more_options }));

describe("ConnectScreen", () => {
  beforeEach(async () => {
    await locale.set("en");
  });

  it("asks for the address first and then for username and password", async () => {
    setup();
    expect(screen.getByRole("heading", { name: en.connect_welcome_title })).toBeInTheDocument();
    expect(screen.getByLabelText(en.connect_url_label)).toHaveFocus();
    expect(screen.getByRole("button", { name: en.connect_continue })).toBeDisabled();
    expect(screen.queryByTestId("sign-in-form")).not.toBeInTheDocument();

    await checkAddress("paperless.example.com");

    expect(screen.queryByLabelText(en.connect_url_label)).not.toBeInTheDocument();
    expect(screen.getByRole("heading", { name: en.signin_heading })).toBeInTheDocument();
    expect(screen.getByTestId("sign-in-instance")).toHaveTextContent("Paperless-AI · paperless.example.com");
    expect(screen.getByLabelText(en.signin_username)).toHaveFocus();
    expect(screen.queryByLabelText(en.signin_device_name), "an option").not.toBeInTheDocument();
    expect(screen.queryByTestId("not-encrypted")).not.toBeInTheDocument();
  });

  it("welcomes only without an Account", () => {
    setup({}, () => {});
    expect(screen.getByRole("heading", { name: en.connect_add_title })).toBeInTheDocument();
    expect(screen.queryByText(en.connect_welcome_title)).not.toBeInTheDocument();
  });

  it("goes back to the address and keeps it and the username, but not the password", async () => {
    setup();
    await checkAddress("paperless.example.com");
    await fireEvent.input(screen.getByLabelText(en.signin_username), { target: { value: "anna" } });
    await fireEvent.input(screen.getByLabelText(en.signin_password), { target: { value: FAKE_PASSWORD } });
    await fireEvent.click(screen.getByRole("button", { name: en.connect_change_label }));

    expect(screen.queryByTestId("sign-in-form")).not.toBeInTheDocument();
    expect(screen.getByLabelText(en.connect_url_label)).toHaveValue("paperless.example.com");
    expect(screen.getByLabelText(en.connect_url_label)).toHaveFocus();

    await checkAddress("ngx3.example");
    expect(screen.getByTestId("sign-in-instance")).toHaveTextContent("Paperless-ngx · ngx3.example");
    expect(screen.getByLabelText(en.signin_username)).toHaveValue("anna");
    expect(screen.getByLabelText(en.signin_password)).toHaveValue("");
    expect(screen.getByLabelText(en.signin_password)).toHaveFocus();
  });

  it("shows the sign-in for an Account at once and lets the user repeat a failed check", async () => {
    const instances: Record<string, InstanceCheck> = { "https://nas.example": { kind: "notFound" } };
    const { controller, fake } = setup(instances, () => {});
    const answer = fake.holdNext("checkInstance");
    controller.open({ id: 1, kind: "paperlessNgx", instanceUrl: "https://nas.example", userId: "3", displayName: "Anna" });

    expect(await screen.findByRole("heading", { name: en.connect_again_title })).toBeInTheDocument();
    expect(screen.getByTestId("sign-in-instance")).toHaveTextContent("Paperless-ngx · nas.example");
    expect(screen.queryByRole("button", { name: en.connect_change_label })).not.toBeInTheDocument();
    expect(screen.getByText(en.connect_checking)).toBeInTheDocument();
    expect(screen.getByTestId("sign-in-form")).toBeDisabled();

    answer();
    expect(await screen.findByTestId("connect-message")).toHaveTextContent(en.connect_not_found);
    expect(screen.getByTestId("sign-in-form")).toBeDisabled();

    vi.spyOn(fake, "checkInstance").mockResolvedValue({
      kind: "connected",
      url: "https://nas.example",
      instanceKind: "paperlessNgx",
      encrypted: true,
      version: null,
      passwordSignIn: true,
      singleSignOn: "notOffered",
      providers: [],
    });
    await fireEvent.click(screen.getByRole("button", { name: en.connect_retry }));
    await vi.waitFor(() => expect(screen.getByTestId("sign-in-form")).toBeEnabled());
    expect(screen.queryByTestId("connect-message")).not.toBeInTheDocument();
    expect(screen.getByLabelText(en.signin_username)).toHaveFocus();
  });

  it("warns next to the password for a local http address", async () => {
    setup({
      "http://nas.local:3000": {
        kind: "connected",
        url: "http://nas.local:3000",
        instanceKind: "paperlessAi",
        encrypted: false,
        version: "4.9.1",
        passwordSignIn: true,
        singleSignOn: "notOffered",
        providers: [],
      },
    });
    await checkAddress("http://nas.local:3000/");

    expect(screen.getByTestId("sign-in-instance")).toHaveTextContent("Paperless-AI · http://nas.local:3000");
    expect(screen.getByTestId("not-encrypted")).toHaveTextContent(en.signin_not_encrypted);
  });

  it("asks for the Paperless-ngx password first and reaches the API token and back", async () => {
    setup();
    await checkAddress("ngx3.example");

    const form = screen.getByTestId("sign-in-form");
    expect(within(form).getByLabelText(en.signin_password)).toHaveAccessibleDescription(en.signin_password_ngx_hint);
    await openOptions();
    expect(within(form).queryByLabelText(en.signin_device_name)).not.toBeInTheDocument();
    expect(within(form).queryByText(en.signin_use_api_key)).not.toBeInTheDocument();

    await fireEvent.click(within(form).getByRole("button", { name: en.signin_use_api_token }));
    expect(screen.getByRole("heading", { name: en.signin_api_token_heading })).toBeInTheDocument();
    expect(within(form).getByText(en.signin_api_token_hint)).toBeInTheDocument();
    expect(within(form).getByLabelText(en.signin_api_token)).toHaveFocus();
    expect(within(form).queryByLabelText(en.signin_password)).not.toBeInTheDocument();
    expect(within(form).queryByRole("button", { name: en.signin_more_options })).not.toBeInTheDocument();
    await fireEvent.click(within(form).getByRole("button", { name: en.signin_use_password }));
    expect(within(form).getByLabelText(en.signin_password)).toBeInTheDocument();
    expect(within(form).getByRole("button", { name: en.signin_more_options })).toHaveAttribute("aria-expanded", "false");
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
    await openOptions();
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
    await fireEvent.click(screen.getByRole("button", { name: de.connect_continue }));
    await fireEvent.click(await screen.findByRole("button", { name: de.signin_more_options }));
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
    expect(screen.queryByTestId("sign-in-form")).not.toBeInTheDocument();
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
  ])("shows the message for %o and stays at the address", async (answer, text) => {
    setup({ "https://nas.example": answer });
    await checkAddress("nas.example");

    expect(screen.getByTestId("connect-message")).toHaveTextContent(text);
    expect(screen.queryByTestId("sign-in-form")).not.toBeInTheDocument();
    await fireEvent.input(screen.getByLabelText(en.connect_url_label), { target: { value: "other.example" } });
    expect(screen.queryByTestId("connect-message")).not.toBeInTheDocument();
  });

  it("signs in with username and password", async () => {
    const { signIn, signedIn } = setup();
    await signIn.load();
    await checkAddress("paperless.example.com");
    await openOptions();
    expect(screen.getByLabelText(en.signin_device_name)).toHaveValue("Paperless-AI Desktop (fake-pc)");
    expect(screen.getByLabelText(en.signin_device_name)).toHaveAttribute("maxlength", "60");

    await enterCredentials("anna", FAKE_PASSWORD);

    await vi.waitFor(() =>
      expect(signedIn).toHaveBeenCalledWith({
        kind: "signedIn",
        account: { id: 1, kind: "paperlessAi", instanceUrl: "https://paperless.example.com", userId: "1", displayName: "Anna" },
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
    expect(screen.queryByRole("button", { name: en.signin_more_options })).not.toBeInTheDocument();
    expect(screen.getByTestId("sign-in-instance")).toBeInTheDocument();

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
    await openOptions();
    const answer = fake.holdNext("signIn");
    await enterCredentials("anna", FAKE_PASSWORD);
    expect(screen.getByRole("button", { name: en.connect_change_label })).toBeDisabled();
    expect(screen.getByRole("button", { name: en.signin_use_api_key })).toBeDisabled();

    answer();
    await vi.waitFor(() => expect(signedIn).toHaveBeenCalledOnce());
  });

  it("leaves the code step when the address changes", async () => {
    setup();
    await checkAddress("paperless.example.com");
    await enterCredentials("bob", FAKE_PASSWORD);
    await screen.findByLabelText(en.signin_code);

    await fireEvent.click(screen.getByRole("button", { name: en.connect_change_label }));
    await checkAddress("paperless.example.org");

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

  it("offers single sign-on after the password, and waits for the browser", async () => {
    const { signedIn, fake } = setup();
    await checkAddress("appsso.example.com");
    const button = await screen.findByRole("button", { name: en.signin_sso });
    const password = screen.getByLabelText(en.signin_password);
    expect(password.compareDocumentPosition(button) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    await fireEvent.click(button);
    expect(screen.getByText(en.signin_sso_heading)).toBeInTheDocument();
    expect(screen.getByText(en.signin_sso_waiting)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: en.connect_change_label })).toBeDisabled();
    await fireEvent.click(screen.getByRole("button", { name: en.connect_cancel }));
    expect(screen.getByLabelText(en.signin_password)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: en.signin_sso }));
    fake.returnFromBrowser();
    await vi.waitFor(() => expect(signedIn).toHaveBeenCalledOnce());
  });

  it("asks for no password where only single sign-on works", async () => {
    setup();
    await checkAddress("ssoonly.example.com");
    const button = await screen.findByRole("button", { name: en.signin_sso });
    expect(button).toHaveFocus();
    expect(screen.queryByLabelText(en.signin_password)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: en.signin_submit })).not.toBeInTheDocument();
    await openOptions();
    expect(screen.getByRole("button", { name: en.signin_use_api_key })).toBeInTheDocument();
  });

  it("explains why a name without encryption has no single sign-on", async () => {
    setup();
    await checkAddress("http://appsso.local");
    expect(await screen.findByTestId("sso-needs-https")).toHaveTextContent(en.signin_sso_needs_https);
    expect(screen.queryByRole("button", { name: en.signin_sso })).not.toBeInTheDocument();
  });

  it("has a button per provider of Paperless-ngx, and the two-factor step after it", async () => {
    const { signedIn, fake, signIn } = setup();
    await signIn.load();
    await checkAddress("ngx-sso2-mfa.example.com");
    const button = await screen.findByRole("button", { name: "Sign in with Authentik" });
    expect(screen.getByRole("button", { name: "Sign in with Company Login" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: en.signin_sso })).not.toBeInTheDocument();
    expect(screen.getByLabelText(en.signin_password)).toBeInTheDocument();

    await fireEvent.click(button);
    expect(await screen.findByTestId("provider-hosts")).toHaveTextContent("auth.example.com");
    expect(screen.queryByTestId("return-address")).not.toBeInTheDocument();
    const open = screen.getByRole("button", { name: en.signin_sso_open });
    expect(open).toHaveFocus();
    await fireEvent.click(open);
    expect(screen.getByText(en.signin_sso_hint_ngx)).toBeInTheDocument();
    expect(screen.getByTestId("return-address")).toHaveTextContent(en.signin_sso_setup_ngx_hint);
    fake.returnFromBrowser();
    await fireEvent.input(await screen.findByLabelText(en.signin_code), { target: { value: "123456" } });
    await fireEvent.click(screen.getByRole("button", { name: en.signin_code_submit }));
    await vi.waitFor(() => expect(signedIn).toHaveBeenCalledOnce());
  });

  it("names every server of the provider, and Cancel leads back", async () => {
    setup();
    await checkAddress("ngx-sso2.example.com");
    await fireEvent.click(await screen.findByRole("button", { name: "Sign in with Company Login" }));
    const hosts = within(await screen.findByTestId("provider-hosts")).getAllByRole("listitem");
    expect(hosts.map((host) => host.textContent)).toEqual(["login.company.example", "tokens.company.example"]);
    await fireEvent.click(screen.getByRole("button", { name: en.connect_cancel }));
    expect(screen.getByRole("button", { name: "Sign in with Company Login" })).toBeEnabled();
    expect(screen.queryByTestId("provider-hosts")).not.toBeInTheDocument();
  });

  it("explains the setup when Paperless-ngx does not take the sign-in, and leads to the API token", async () => {
    const { fake, signIn } = setup();
    await signIn.load();
    await checkAddress("ngx-sso-tokenrefused.example.com");
    await fireEvent.click(await screen.findByRole("button", { name: "Sign in with Authentik" }));
    await fireEvent.click(await screen.findByRole("button", { name: en.signin_sso_open }));
    fake.returnFromBrowser();
    const message = await screen.findByTestId("sign-in-message");
    expect(message).toHaveTextContent(en.signin_error_sso_token_refused);
    expect(screen.getByTestId("return-address")).toHaveTextContent(en.signin_sso_setup_ngx_title);
    await fireEvent.click(within(message).getByRole("button", { name: en.signin_use_api_token }));
    expect(screen.getByLabelText(en.signin_api_token)).toHaveFocus();
  });

  it("copies the return address an administrator has to allow", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    onTestFinished(() => void vi.unstubAllGlobals());
    const { signIn } = setup();
    await signIn.load();
    await checkAddress("appsso.example.com");
    await fireEvent.click(await screen.findByRole("button", { name: en.signin_sso }));
    const hint = screen.getByTestId("return-address");
    expect(hint).toHaveTextContent("io.github.xxroxxerxx.paperlessai:/oauth/callback");
    await fireEvent.click(within(hint).getByRole("button", { name: en.signin_sso_copy }));
    expect(writeText).toHaveBeenCalledWith("io.github.xxroxxerxx.paperlessai:/oauth/callback");
    expect(await within(hint).findByText(en.signin_sso_copied)).toBeInTheDocument();
  });

  it("reaches the API key from the options and back", async () => {
    setup();
    await checkAddress("paperless.example.com");
    await openOptions();
    await fireEvent.click(screen.getByRole("button", { name: en.signin_use_api_key }));
    expect(screen.getByLabelText(en.signin_api_key)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: en.signin_use_password }));
    expect(screen.getByLabelText(en.signin_password)).toBeInTheDocument();
  });

  it("speaks German", async () => {
    await locale.set("de");
    setup();
    await fireEvent.input(screen.getByLabelText(de.connect_url_label), { target: { value: "old.example" } });
    await fireEvent.click(screen.getByRole("button", { name: de.connect_continue }));

    expect(await screen.findByTestId("connect-message")).toHaveTextContent(
      "Paperless-AI 4.9.0 oder neuer ist erforderlich (gefunden: 4.8.2)",
    );
    expect(screen.getByText(de.connect_welcome_title)).toBeInTheDocument();
  });

  it("signs in behind a proxy, shows only the stored names later and removes a header", async () => {
    const { controller, signIn, signedIn, fake } = setup();
    expect(screen.queryByText(en.proxy_headers_hint)).not.toBeInTheDocument();
    await checkAddress("proxy.example.com");
    expect(screen.getByTestId("connect-message")).toHaveTextContent(en.connect_proxy_answers);
    expect(screen.getByText(en.proxy_headers_hint)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: en.proxy_header_add }));
    const name = screen.getByLabelText(en.proxy_header_name);
    await vi.waitFor(() => expect(name).toHaveFocus());
    await fireEvent.input(name, { target: { value: "Cookie" } });
    await fireEvent.input(screen.getByLabelText(en.proxy_header_value), { target: { value: "demo" } });
    await fireEvent.click(screen.getByRole("button", { name: en.connect_continue }));
    expect(await screen.findByTestId("proxy-header-problem")).toHaveTextContent("Cookie");
    expect(name).toHaveAccessibleDescription(/Cookie/);

    await fireEvent.input(name, { target: { value: "X-Proxy-Auth" } });
    await fireEvent.click(screen.getByRole("button", { name: en.connect_continue }));
    await screen.findByTestId("sign-in-form");
    await enterCredentials("anna", FAKE_PASSWORD);
    await vi.waitFor(() => expect(signedIn).toHaveBeenCalled());
    const account = signedIn.mock.calls[0][0].account;
    expect((await fake.getStoredOptions(account.id)).proxyHeaderNames).toEqual(["X-Proxy-Auth"]);

    // Again: the header is there by name, and the check gets through with its stored value.
    controller.open(account);
    signIn.reset(account.id);
    await vi.waitFor(() => expect(controller.canSignIn).toBe(true));
    await fireEvent.click(screen.getByRole("button", { name: en.connect_advanced_options }));
    expect(screen.getByLabelText(en.proxy_header_name)).toHaveValue("X-Proxy-Auth");
    expect(screen.getByLabelText(en.proxy_header_name)).toHaveAttribute("readonly");
    expect(screen.getByLabelText(en.proxy_header_value)).toHaveValue("");
    expect(screen.getByLabelText(en.proxy_header_value)).toHaveAttribute("placeholder", en.proxy_header_unchanged);

    await fireEvent.click(screen.getByRole("button", { name: en.proxy_header_remove }));
    expect(screen.getByTestId("sign-in-form")).toBeDisabled();
    await fireEvent.click(screen.getByRole("button", { name: en.connect_continue }));
    await vi.waitFor(() => expect(screen.getByTestId("connect-message")).toHaveTextContent(en.connect_proxy_answers));
  });

  it("locks the options of an Account until its stored headers are known", async () => {
    const { controller, fake } = setup();
    fake.failNext("getStoredOptions");
    controller.open({
      id: 1, kind: "paperlessAi", instanceUrl: "https://paperless.example.com", userId: "1", displayName: "Anna",
    });
    expect(await screen.findByTestId("connect-message")).toHaveTextContent(en.connect_stored_options_unavailable);
    await fireEvent.click(screen.getByRole("button", { name: en.connect_advanced_options }));
    expect(screen.getByRole("button", { name: en.proxy_header_add })).toBeDisabled();
    expect(screen.getByTestId("sign-in-form")).toBeDisabled();

    await fireEvent.click(screen.getByRole("button", { name: en.connect_retry }));
    await vi.waitFor(() => expect(screen.getByTestId("sign-in-form")).toBeEnabled());
    expect(screen.getByRole("button", { name: en.proxy_header_add })).toBeEnabled();
  });

  it("signs in with a client certificate, shows it later and removes it", async () => {
    const { controller, signIn, signedIn, fake } = setup();
    await checkAddress("mtls.example.com");
    expect(screen.getByTestId("connect-message")).toHaveTextContent(en.connect_certificate_missing);

    await fireEvent.click(screen.getByRole("button", { name: en.client_certificate_choose }));
    const password = await screen.findByLabelText(en.client_certificate_password);
    await vi.waitFor(() => expect(password).toHaveFocus());
    expect(screen.getByText("laptop.p12")).toBeInTheDocument();
    await fireEvent.input(password, { target: { value: "nope" } });
    await fireEvent.keyDown(password, { key: "Enter" });
    expect(await screen.findByTestId("client-certificate-problem")).toHaveTextContent(
      en.client_certificate_error_wrong_password,
    );
    expect(password).toHaveAccessibleDescription(en.client_certificate_error_wrong_password);

    await fireEvent.input(password, { target: { value: "demo" } });
    await fireEvent.click(screen.getByRole("button", { name: en.client_certificate_use }));
    expect(await screen.findByTestId("client-certificate")).toHaveTextContent("Anna Laptop");
    expect(screen.queryByLabelText(en.client_certificate_password)).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: en.connect_continue }));
    await screen.findByTestId("sign-in-form");
    await enterCredentials("anna", FAKE_PASSWORD);
    await vi.waitFor(() => expect(signedIn).toHaveBeenCalled());
    const account = signedIn.mock.calls[0][0].account;
    expect((await fake.getStoredOptions(account.id)).clientCertificate?.subject).toBe("Anna Laptop");

    controller.open(account);
    signIn.reset(account.id);
    await vi.waitFor(() => expect(controller.canSignIn).toBe(true));
    await fireEvent.click(screen.getByRole("button", { name: en.connect_advanced_options }));
    expect(screen.getByTestId("client-certificate")).toHaveTextContent("Anna Laptop");
    await fireEvent.click(screen.getByRole("button", { name: en.client_certificate_remove }));
    await fireEvent.click(screen.getByRole("button", { name: en.connect_continue }));
    await vi.waitFor(() =>
      expect(screen.getByTestId("connect-message")).toHaveTextContent(en.connect_certificate_missing),
    );
  });

  it("opens the options of an Account when a proxy refuses the sign-in", async () => {
    const { controller, signIn, fake } = setup();
    controller.open({
      id: 1, kind: "paperlessAi", instanceUrl: "https://paperless.example.com", userId: "1", displayName: "Anna",
    });
    await vi.waitFor(() => expect(controller.canSignIn).toBe(true));
    vi.spyOn(fake, "signIn").mockResolvedValue({ kind: "failed", reason: "proxyRefused", message: null });
    signIn.username = "anna";
    signIn.password = FAKE_PASSWORD;
    await signIn.submit();
    await vi.waitFor(() => expect(controller.options.open).toBe(true));
    expect(screen.getByTestId("sign-in-message")).toHaveTextContent(en.connect_proxy_answers);
  });
});
