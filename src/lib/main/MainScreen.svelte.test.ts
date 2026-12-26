import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { AppController } from "../app/app-controller.svelte";
import { AboutController } from "../settings/about-controller.svelte";
import { LogsController } from "../settings/logs-controller.svelte";
import { SettingsController } from "../settings/settings-controller.svelte";
import { DEMO_ACCOUNTS } from "../tauri/demo-accounts";
import type { Account } from "../tauri/desktop-adapter";
import { DEMO_ACTIVITY, DEMO_FAILED_SYNCHRONIZATIONS, FakeDesktopAdapter, type FakeOptions } from "../tauri/fake-desktop-adapter";
import { UpdateController } from "../update/update-controller.svelte";
import MainScreen from "./MainScreen.svelte";

const account: Account = {
  id: 1, kind: "paperlessAi", instanceUrl: "https://paperless.example.com", userId: "2", displayName: "bob", name: "Private",
};

/** The main window on `fake`, with its Accounts loaded. */
async function open(fake: FakeDesktopAdapter) {
  const app = new AppController(fake);
  await app.load();
  const onAddAccount = vi.fn();
  const onSignInAgain = vi.fn();
  render(MainScreen, {
    app,
    logs: new LogsController(fake),
    settings: new SettingsController(fake, document.createElement("html")),
    about: new AboutController(fake, async () => ({ rust: [], npm: [] })),
    updates: new UpdateController(fake),
    onAddAccount,
    onSignInAgain,
  });
  return { app, fake, onAddAccount, onSignInAgain };
}

const openWith = (options: FakeOptions = {}, shown = account) => open(new FakeDesktopAdapter({ account: shown, ...options }));
const openDemo = () => open(new FakeDesktopAdapter({ accounts: DEMO_ACCOUNTS }));
const tabs = () => screen.getAllByTestId("account-tab");

describe("Accounts in the sidebar", () => {
  it("lists them in the order they were added, with name, host, state and failures", async () => {
    await locale.set("en");
    await openDemo();
    const icon = (tab: HTMLElement) => within(tab).getByTestId("account-status-icon").getAttribute("data-status");
    await waitFor(() => expect(tabs().map(icon)).toEqual(["problems", "synchronized", "paused", "signInRequired"]));
    expect(screen.getAllByTestId("account-tab-name").map((name) => name.textContent)).toEqual(["Private", "Company", "Club", "Archive"]);
    expect(tabs()[1]).toHaveTextContent("ngx.example.com");
    expect(tabs()[0]).toHaveAccessibleName(/Private.*Some files could not be synchronized.*2 failed synchronizations/);
    expect(tabs()[3]).toHaveAccessibleName(/Archive.*Sign-in required/);
    expect(screen.getAllByTestId("account-tab-failed")).toHaveLength(1);
  });

  it("follow a new Account Name at once; two may have the same", async () => {
    await locale.set("en");
    await openDemo();
    await fireEvent.click(screen.getByTestId("account-page-details"));
    await fireEvent.click(screen.getByTestId("account-rename"));
    await fireEvent.input(screen.getByRole("textbox", { name: en.setup_name_label }), { target: { value: "Company" } });
    await fireEvent.submit(screen.getByTestId("account-rename-form"));
    await waitFor(() => expect(tabs()[0]).toHaveTextContent("Company"));
    expect(screen.getByTestId("account-name")).toHaveTextContent("Company");
    expect(tabs()[0]).toHaveTextContent("paperless.example.com");
    expect(tabs()[1]).toHaveTextContent("Company");
    expect(tabs()[1]).toHaveTextContent("ngx.example.com");
  });

  it("gives each state another shape and a text in both languages", async () => {
    await locale.set("en");
    const { fake } = await openWith();
    const shapes = new Set<string>();
    const states = [
      ["synchronized", "status_synchronized"],
      ["synchronizing", "status_synchronizing"],
      ["paused", "status_paused"],
      ["offline", "status_offline"],
      ["httpRefused", "status_http_refused"],
      ["proxyRefused", "status_proxy_refused"],
      ["clientCertificateMissing", "status_certificate_missing"],
      ["clientCertificateRefused", "status_certificate_refused"],
      ["clientCertificateExpired", "status_certificate_expired"],
      ["signInRequired", "status_sign_in_required"],
      ["companionMode", "status_companion_mode"],
    ] as const;
    for (const [status, label] of states) {
      fake.setSyncStatus(status);
      await waitFor(() => expect(screen.getByTestId("account-status-icon")).toHaveAttribute("data-status", status));
      shapes.add(screen.getByTestId("account-status-icon").innerHTML);
      expect(tabs()[0]).toHaveAccessibleName(new RegExp(en[label]));
      await locale.set("de");
      expect(tabs()[0]).toHaveAccessibleName(new RegExp(de[label]));
      await locale.set("en");
    }
    expect(shapes.size).toBe(states.length);
  });

  it("shows long names in full in the tooltip", async () => {
    const name = "The archive of the allotment garden association, received invoices";
    await openWith({}, { ...account, name });
    expect(tabs()[0].title).toContain(name);
    expect(tabs()[0].title).toContain(account.instanceUrl);
  });

  it("opens an Account's tab without showing anything of the previous one", async () => {
    await locale.set("en");
    const { fake } = await openDemo();
    expect(tabs()[0]).toHaveAttribute("aria-current", "page");
    expect(await screen.findAllByTestId("failed-synchronization")).toHaveLength(2);
    fake.holdAll("listWatchedFolders");
    fake.holdAll("getInstanceInfo");

    await fireEvent.click(tabs()[1]);
    expect(tabs()[1]).toHaveAttribute("aria-current", "page");
    expect(tabs()[0]).not.toHaveAttribute("aria-current");
    expect(screen.getByTestId("account-name")).toHaveTextContent("Company");
    expect(screen.queryByTestId("failed-synchronization")).not.toBeInTheDocument();
    expect(screen.getByTestId("sync-view")).not.toHaveTextContent("/home/anna/Documents/Paperless");
    expect(screen.queryByTestId("account-mode")).not.toBeInTheDocument();
  });

  it("keeps running progress while another tab is open", async () => {
    await locale.set("en");
    const { fake } = await openDemo();
    fake.forAccount(2).setSyncStatus("synchronizing");
    await fireEvent.click(tabs()[1]);
    await fireEvent.click(tabs()[0]);
    fake.forAccount(2).emitSyncProgress({ currentFile: "a.pdf", done: 3, total: 10, bytesPerSecond: 1 });
    expect(screen.getByTestId("sync-status-title")).not.toHaveTextContent("Synchronizing 4 of 10");
    await fireEvent.click(tabs()[1]);
    expect(screen.getByTestId("sync-status-title")).toHaveTextContent("Synchronizing 4 of 10");
  });

  it("says that an added Account was there already, until dismissed", async () => {
    await locale.set("en");
    const { app } = await openDemo();
    app.openSignIn();
    app.signedIn({ kind: "signedIn", account: DEMO_ACCOUNTS[1].account!, added: false });
    const notice = await screen.findByTestId("account-already-added");
    expect(notice).toHaveTextContent(en.account_already_added);
    expect(screen.getByTestId("account-name")).toHaveTextContent("Company");
    await fireEvent.click(within(notice).getByRole("button", { name: en.account_already_added_dismiss }));
    expect(screen.queryByTestId("account-already-added")).not.toBeInTheDocument();
  });

  it("offers to add an Account", async () => {
    await locale.set("de");
    const { onAddAccount } = await openWith();
    await fireEvent.click(screen.getByRole("button", { name: de.accounts_add }));
    expect(onAddAccount).toHaveBeenCalledOnce();
  });
});

describe("MainScreen", () => {
  it("has three pages for an Account, and Settings and Info for the app", async () => {
    for (const [language, copy] of [["de", de], ["en", en]] as const) {
      await locale.set(language);
      await openWith();
      const pages = within(screen.getByRole("navigation", { name: copy.account_nav_label }));
      expect(pages.getAllByRole("button").map((button) => button.textContent?.trim())).toEqual([
        copy.nav_sync, copy.nav_activity, copy.nav_account,
      ]);
      const own = within(screen.getByRole("navigation", { name: copy.nav_label }));
      expect(own.getAllByRole("button").map((button) => button.textContent?.trim())).toEqual([copy.nav_settings, copy.nav_info]);
      if (language === "de") document.body.innerHTML = "";
    }
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Private");
    expect(screen.getByTestId("sync-view")).toBeInTheDocument();

    await fireEvent.click(screen.getByTestId("account-page-activity"));
    expect(screen.getByRole("heading", { name: en.activity_title })).toBeInTheDocument();
    expect(screen.queryByTestId("sync-view")).not.toBeInTheDocument();
    expect(screen.getByTestId("account-page-activity")).toHaveAttribute("aria-current", "page");

    await fireEvent.click(screen.getByTestId("account-page-details"));
    expect(screen.getByTestId("account-details")).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: en.nav_settings }));
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(en.nav_settings);
    expect(screen.getByTestId("settings")).toBeInTheDocument();
    expect(tabs()[0]).not.toHaveAttribute("aria-current");

    await fireEvent.click(screen.getByRole("button", { name: en.nav_info }));
    expect(screen.getByTestId("settings-about")).toBeInTheDocument();
    expect(screen.getByTestId("logs-open-folder")).toBeInTheDocument();
  });

  it("shows the Watched Folders and the Activity of the Account", async () => {
    await locale.set("en");
    await openWith({ activity: DEMO_ACTIVITY });
    expect(screen.getByTestId("account-instance")).toHaveTextContent("https://paperless.example.com");
    expect(screen.getByRole("heading", { name: en.folders_title })).toBeInTheDocument();
    expect(await screen.findByTestId("folders-empty")).toBeInTheDocument();
    await fireEvent.click(screen.getByTestId("account-page-activity"));
    expect(await screen.findAllByTestId("activity-entry")).toHaveLength(DEMO_ACTIVITY.length);
  });

  it("shows the Problems section only while there are Failed Synchronizations", async () => {
    await locale.set("en");
    await openWith({ failedSynchronizations: DEMO_FAILED_SYNCHRONIZATIONS });
    expect(await screen.findByRole("heading", { name: /Problems/ })).toBeInTheDocument();
    expect(screen.getAllByTestId("failed-synchronization")).toHaveLength(2);
    await fireEvent.click(screen.getByRole("button", { name: en.problems_retry_all }));
    await waitFor(() => expect(screen.queryByTestId("account-tab-failed")).not.toBeInTheDocument());
  });

  it("says that the database of an Account cannot be opened, and that a sign-out failed", async () => {
    const broken = { ...account, instanceUrl: "https://broken.example" };
    await locale.set("de");
    const { fake, onSignInAgain } = await openWith({}, broken);
    expect(screen.getByRole("alert")).toHaveTextContent(de.account_unavailable_title);
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Private");
    expect(screen.queryByTestId("account-page-sync")).not.toBeInTheDocument();
    fake.failNext("removeAccount");
    await fireEvent.click(screen.getByTestId("account-remove"));
    await fireEvent.click(screen.getByTestId("account-remove-confirm"));
    expect(await screen.findByTestId("account-remove-failed")).toHaveTextContent(de.remove_account_failed);
    fake.failNext("signOut");
    await fireEvent.click(screen.getByRole("button", { name: de.main_sign_out }));
    expect(await screen.findByTestId("sign-out-failed")).toHaveTextContent(de.sign_out_failed);

    await fireEvent.click(screen.getByRole("button", { name: de.main_sign_out }));
    expect(await screen.findByText(de.account_unavailable_signed_out)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: de.main_sign_out })).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: de.status_sign_in_again }));
    expect(onSignInAgain).toHaveBeenCalledOnce();
  });

  it("names the archive mode", async () => {
    await locale.set("en");
    await openWith({ archiveMode: "builtin" });
    expect(await screen.findByTestId("account-mode")).toHaveTextContent(en.main_mode_builtin);
    expect(screen.queryByTestId("account-not-encrypted")).not.toBeInTheDocument();
  });

  it("names Paperless-ngx with its version", async () => {
    await locale.set("en");
    const ngx = { ...account, kind: "paperlessNgx" as const, instanceUrl: "https://ngx2.example" };
    await openWith({ instanceKind: "paperlessNgx", instanceVersion: "2.16.3" }, ngx);
    expect(await screen.findByTestId("account-mode")).toHaveTextContent("Paperless-ngx 2.16.3");
    expect(screen.getByTestId("account-instance")).toHaveTextContent("https://ngx2.example");
  });

  it("shows Not encrypted for an http:// Instance and the Built-in Archive in German", async () => {
    await locale.set("de");
    await openWith({ archiveMode: "builtin" }, { ...account, instanceUrl: "http://192.168.1.20:3000" });
    expect(await screen.findByTestId("account-mode")).toHaveTextContent(de.main_mode_builtin);
    expect(screen.getByTestId("account-not-encrypted")).toHaveTextContent(de.connect_not_encrypted);
  });
});

describe("SyncStatusPanel in the header", () => {
  const status = (text: string) => within(screen.getByTestId("sync-status")).findByText(text);

  const renderWith = async (fake: FakeDesktopAdapter) => {
    const opened = await open(fake);
    await status(en.status_synchronized);
    return opened;
  };

  it("shows each overall state with its token colour", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ account });
    await renderWith(fake);
    const title = () => screen.getByTestId("sync-status-title");
    expect(title()).toHaveClass("text-success");

    fake.setSyncStatus("synchronizing");
    await status(en.status_synchronizing);
    expect(title()).toHaveClass("text-info");

    fake.setSyncStatus("paused");
    await status(en.status_paused);
    expect(title()).toHaveClass("text-warn");

    fake.setSyncStatus("offline");
    await status(en.status_offline);
    expect(title()).toHaveClass("text-warn");
    expect(screen.getByTestId("sync-offline-hint")).toHaveTextContent(
      "Waiting for paperless.example.com.",
    );

    fake.setSyncStatus("signInRequired");
    await status(en.status_sign_in_required);
    expect(title()).toHaveClass("text-danger");
  });

  it("shows n of m, the current file, the rate and what is left while running", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ account });
    await renderWith(fake);
    fake.setSyncStatus("synchronizing");
    fake.emitSyncProgress({ currentFile: "2026/invoice.pdf", done: 3, total: 10, bytesPerSecond: 1_250_000 });

    expect(await screen.findByText("Synchronizing 4 of 10")).toBeInTheDocument();
    expect(screen.getByTestId("sync-current-file")).toHaveTextContent("2026/invoice.pdf");
    expect(screen.getByTestId("sync-remaining")).toHaveTextContent("7 files left");
    expect(screen.getByTestId("sync-rate")).toHaveTextContent("1.3 MB/s");

    fake.emitSyncProgress({ currentFile: "last.pdf", done: 9, total: 10, bytesPerSecond: 0 });
    expect(await screen.findByText("1 file left")).toBeInTheDocument();
    expect(screen.queryByTestId("sync-rate")).not.toBeInTheDocument();
  });

  it("speaks German while running", async () => {
    await locale.set("de");
    const fake = new FakeDesktopAdapter({ account });
    await open(fake);
    await status(de.status_synchronized);
    fake.setSyncStatus("synchronizing");
    fake.emitSyncProgress({ currentFile: "a.pdf", done: 0, total: 2, bytesPerSecond: 2_500 });
    expect(await screen.findByText("Synchronisiere 1 von 2")).toBeInTheDocument();
    expect(screen.getByTestId("sync-remaining")).toHaveTextContent("noch 2 Dateien");
    expect(screen.getByTestId("sync-rate")).toHaveTextContent("2,5 kB/s");
  });

  it("pauses and resumes with the button", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ account });
    await renderWith(fake);
    await fireEvent.click(screen.getByRole("button", { name: en.status_pause }));
    expect(await status(en.status_paused)).toBeInTheDocument();
    expect(await fake.getSyncPaused()).toBe(true);

    await fireEvent.click(screen.getByRole("button", { name: en.status_resume }));
    expect(await status(en.status_synchronized)).toBeInTheDocument();
    expect(await fake.getSyncPaused()).toBe(false);
  });

  it("offers to sign in again instead of pausing when the key was refused", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ account });
    const { onSignInAgain } = await renderWith(fake);
    fake.setSyncStatus("signInRequired");
    await fireEvent.click(await screen.findByRole("button", { name: en.status_sign_in_again }));
    expect(onSignInAgain).toHaveBeenCalledOnce();
    expect(screen.queryByRole("button", { name: en.status_pause })).not.toBeInTheDocument();
  });

  it("explains why nothing is sent to an http:// address outside the home network", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ account });
    await renderWith(fake);
    fake.setSyncStatus("httpRefused");
    expect(await screen.findByTestId("sync-status-title")).toHaveTextContent(en.status_http_refused);
    expect(screen.getByTestId("sync-http-refused-hint")).toHaveTextContent("so nothing is sent");
    expect(screen.getByRole("button", { name: en.status_pause })).toBeInTheDocument();

    await locale.set("de");
    expect(await status(de.status_http_refused)).toBeInTheDocument();
    expect(screen.getByTestId("sync-http-refused-hint")).toHaveTextContent("Deshalb wird nichts gesendet");
  });

  it("offers an Account for the Paperless-ngx that a Paperless-AI now keeps its archive in", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ account });
    const { onAddAccount } = await renderWith(fake);
    fake.setSyncStatus("companionMode");
    expect(await screen.findByTestId("sync-status-title")).toHaveTextContent(en.status_companion_mode);
    expect(screen.getByTestId("sync-companion-mode")).toHaveTextContent(
      en.status_companion_mode_hint,
    );
    expect(screen.queryByRole("button", { name: en.status_pause })).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: en.status_companion_mode_add }));
    expect(onAddAccount).toHaveBeenCalledOnce();
  });

  it("names the moved archive in German", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ account });
    await renderWith(fake);
    await locale.set("de");
    fake.setSyncStatus("companionMode");
    expect(await screen.findByText(de.status_companion_mode_hint)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Paperless-ngx-Konto hinzufügen" })).toBeInTheDocument();
  });
});
