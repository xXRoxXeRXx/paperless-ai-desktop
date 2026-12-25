import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import type { Account, AccountState } from "../tauri/desktop-adapter";
import { FakeDesktopAdapter, type FakeOptions } from "../tauri/fake-desktop-adapter";
import AccountDetails from "./AccountDetails.svelte";
import { AccountSession } from "./account-session.svelte";

const ACCOUNT: Account = {
  id: 1, kind: "paperlessAi", instanceUrl: "https://paperless.example/ai", userId: "7", displayName: "Anna Schmidt", name: "Private",
};
const NGX: Account = { ...ACCOUNT, kind: "paperlessNgx", instanceUrl: "https://ngx3.example" };
const NGX_INFO = { instanceKind: "paperlessNgx", archiveMode: null, instanceVersion: "3.5.1" } as const;

function renderWith(options: FakeOptions = {}, account = ACCOUNT, state: AccountState = "signedIn") {
  const fake = new FakeDesktopAdapter({ account, archiveMode: "builtin", instanceVersion: "4.9.2", ...options });
  const session = new AccountSession(fake, { account, state, signedIn: state === "signedIn" });
  const onSignInAgain = vi.fn();
  render(AccountDetails, { session, onSignInAgain });
  return { fake, session, onSignInAgain };
}

describe("AccountDetails", () => {
  it("shows name, user, Instance, archive mode and version, and signs out", async () => {
    await locale.set("en");
    const { session } = renderWith();
    expect(screen.getByTestId("settings-account-name")).toHaveTextContent("Private");
    expect(screen.getByTestId("settings-account-user")).toHaveTextContent("Anna Schmidt");
    expect(screen.getByTestId("settings-account-instance")).toHaveTextContent("https://paperless.example/ai");
    expect(await screen.findByText(en.main_mode_builtin)).toBeInTheDocument();
    expect(screen.getByTestId("settings-account-version")).toHaveTextContent("4.9.2");
    expect(screen.getByText(en.settings_sign_out_hint)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: en.main_sign_out }));
    await waitFor(() => expect(session.state).toBe("signedOut"));
  });

  it("changes the Account Name in place; Escape and Cancel keep it", async () => {
    await locale.set("en");
    const { session } = renderWith();
    const edit = () => fireEvent.click(screen.getByRole("button", { name: en.rename_account }));
    const input = () => screen.getByRole("textbox", { name: en.setup_name_label });
    await edit();
    await waitFor(() => expect(input()).toHaveFocus());
    expect(input()).toHaveValue("Private");
    await fireEvent.input(input(), { target: { value: "Other" } });
    await fireEvent.keyDown(input(), { key: "Escape" });
    expect(screen.getByTestId("settings-account-name")).toHaveTextContent("Private");
    await waitFor(() => expect(screen.getByRole("button", { name: en.rename_account })).toHaveFocus());

    await edit();
    expect(input(), "the draft is gone").toHaveValue("Private");
    await fireEvent.click(screen.getByRole("button", { name: en.rename_account_cancel }));
    expect(session.account.name).toBe("Private");

    await edit();
    await fireEvent.input(input(), { target: { value: " Home " } });
    await fireEvent.submit(screen.getByTestId("account-rename-form"));
    expect(await screen.findByTestId("settings-account-name")).toHaveTextContent("Home");
    expect(session.account.name).toBe("Home");
  });

  it("keeps what was entered when the Account Name cannot be saved", async () => {
    await locale.set("de");
    const { fake, session } = renderWith();
    fake.failNext("renameAccount");
    await fireEvent.click(screen.getByRole("button", { name: de.rename_account }));
    const input = screen.getByRole("textbox", { name: de.setup_name_label });
    await fireEvent.input(input, { target: { value: "Zuhause" } });
    await fireEvent.click(screen.getByRole("button", { name: de.rename_account_save }));
    expect(await screen.findByTestId("account-rename-failed")).toHaveTextContent(de.rename_account_failed);
    expect(input).toHaveValue("Zuhause");
    expect(session.account.name).toBe("Private");

    await fireEvent.click(screen.getByRole("button", { name: de.rename_account_save }));
    expect(await screen.findByTestId("settings-account-name")).toHaveTextContent("Zuhause");
  });

  it("offers to sign in again while signed out", async () => {
    await locale.set("en");
    const { onSignInAgain } = renderWith({}, ACCOUNT, "signedOut");
    expect(screen.queryByRole("button", { name: en.main_sign_out })).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: en.status_sign_in_again }));
    expect(onSignInAgain).toHaveBeenCalledOnce();
  });

  it("names Paperless-ngx with its version instead of an archive mode", async () => {
    await locale.set("en");
    renderWith(NGX_INFO, NGX);
    expect(await screen.findByText("Paperless-ngx 3.5.1")).toBeInTheDocument();
    expect(screen.getByText(en.settings_account_archive)).toBeInTheDocument();
    expect(screen.queryByText(en.settings_account_mode)).toBeNull();
    cleanup();

    await locale.set("de");
    renderWith();
    expect(await screen.findByText(de.main_mode_builtin)).toBeInTheDocument();
    expect(screen.getByText(de.settings_account_mode)).toBeInTheDocument();
    expect(screen.queryByText(de.settings_account_archive)).toBeNull();
  });

  it("offers the Tika setting for Paperless-ngx only, in both languages", async () => {
    await locale.set("en");
    const { fake } = renderWith(NGX_INFO, NGX);
    const tika = await screen.findByRole("switch", { name: en.settings_tika });
    expect(tika).not.toBeChecked();
    expect(screen.getByText(en.settings_tika_hint)).toBeInTheDocument();
    await fireEvent.click(tika);
    await waitFor(async () => expect((await fake.getInstanceInfo()).tikaEnabled).toBe(true));
    expect(tika).toBeChecked();
    cleanup();

    renderWith();
    expect(await screen.findByText(en.main_mode_builtin)).toBeInTheDocument();
    expect(screen.queryByRole("switch", { name: en.settings_tika })).toBeNull();
    cleanup();

    await locale.set("de");
    renderWith(NGX_INFO, NGX);
    expect(await screen.findByRole("switch", { name: de.settings_tika })).toBeInTheDocument();
  });

  it("says when archive mode and version are not known yet, in German", async () => {
    await locale.set("de");
    renderWith({ archiveMode: null, instanceVersion: null });
    expect(await screen.findByText(de.settings_account_mode_unknown)).toBeInTheDocument();
    expect(screen.getByTestId("settings-account-version")).toHaveTextContent(de.settings_about_unknown);
  });

  it("asks before signing out of Paperless-ngx and says the token stays valid", async () => {
    await locale.set("en");
    const { session } = renderWith(NGX_INFO, NGX);
    await fireEvent.click(screen.getByTestId("account-sign-out"));
    const dialog = screen.getByRole("alertdialog", { name: en.sign_out_ngx_title });
    expect(dialog).toHaveTextContent(en.sign_out_ngx_text);
    expect(within(dialog).getByRole("button", { name: en.sign_out_ngx_cancel })).toHaveFocus();

    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(session.state).toBe("signedIn");

    await fireEvent.click(screen.getByTestId("account-sign-out"));
    await locale.set("de");
    expect(screen.getByRole("alertdialog")).toHaveTextContent(de.sign_out_ngx_text);
    await fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: de.main_sign_out }));
    await waitFor(() => expect(session.state).toBe("signedOut"));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });

  it("asks before it removes the Account and says what stays", async () => {
    await locale.set("en");
    const { fake } = renderWith();
    await fireEvent.click(screen.getByTestId("account-remove"));
    const dialog = screen.getByRole("alertdialog", { name: "Remove the account “Private”?" });
    expect(dialog).toHaveTextContent(en.remove_account_text);
    expect(dialog).toHaveTextContent("the documents in Paperless-AI stay");
    expect(dialog).not.toHaveTextContent(en.sign_out_ngx_text);
    await fireEvent.click(within(dialog).getByRole("button", { name: en.remove_account_cancel }));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(await fake.listAccounts()).toHaveLength(1);

    await fireEvent.click(screen.getByTestId("account-remove"));
    const release = fake.holdNext("removeAccount");
    await fireEvent.click(screen.getByTestId("account-remove-confirm"));
    expect(screen.getByTestId("account-remove-confirm")).toBeDisabled();
    release();
    await waitFor(async () => expect(await fake.listAccounts()).toEqual([]));
  });

  it("says that the API Token stays valid, also for an Account that is signed out", async () => {
    await locale.set("de");
    renderWith(NGX_INFO, NGX, "signedOut");
    await fireEvent.click(screen.getByTestId("account-remove"));
    expect(screen.getByRole("alertdialog")).toHaveTextContent(de.sign_out_ngx_text);
  });

  it("disables sign out while it runs", async () => {
    await locale.set("en");
    const { fake } = renderWith();
    const release = fake.holdNext("signOut");
    await fireEvent.click(screen.getByTestId("account-sign-out"));
    expect(screen.getByTestId("account-sign-out")).toBeDisabled();
    release();
  });

  it("names the Proxy Headers and offers to change them", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ account: ACCOUNT });
    vi.spyOn(fake, "getStoredOptions").mockResolvedValue({
      proxyHeaderNames: ["CF-Access-Client-Id", "CF-Access-Client-Secret"],
      clientCertificate: null,
    });
    const session = new AccountSession(fake, { account: ACCOUNT, state: "signedIn", signedIn: true });
    const onSignInAgain = vi.fn();
    render(AccountDetails, { session, onSignInAgain });
    expect(await screen.findByTestId("settings-account-proxy-headers")).toHaveTextContent(
      "CF-Access-Client-Id, CF-Access-Client-Secret",
    );
    await fireEvent.click(screen.getByRole("button", { name: en.status_sign_in_again }));
    expect(onSignInAgain).toHaveBeenCalledOnce();
  });

  it("shows the Client Certificate and when it expired, and offers to change it", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ account: ACCOUNT });
    const clientCertificate = { subject: "Anna Laptop", expiresAt: Date.UTC(2021, 2, 4, 12) };
    vi.spyOn(fake, "getStoredOptions").mockResolvedValue({ proxyHeaderNames: [], clientCertificate });
    const session = new AccountSession(fake, { account: ACCOUNT, state: "signedIn", signedIn: true });
    const onSignInAgain = vi.fn();
    render(AccountDetails, { session, onSignInAgain });
    const shown = await screen.findByTestId("settings-account-certificate");
    expect(shown).toHaveTextContent(/Anna Laptop\s+Expired on Mar 4, 2021/);
    expect(screen.queryByText(en.proxy_headers)).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: en.status_sign_in_again }));
    expect(onSignInAgain).toHaveBeenCalledOnce();
  });

  it("does not mention Proxy Headers or a Client Certificate without any", async () => {
    renderWith();
    await screen.findByText(en.main_mode_builtin);
    expect(screen.queryByText(en.proxy_headers)).not.toBeInTheDocument();
    expect(screen.queryByText(en.client_certificate)).not.toBeInTheDocument();
  });
});
