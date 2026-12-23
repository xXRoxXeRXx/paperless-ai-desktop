import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { WatchedFoldersController } from "../folders/watched-folders-controller.svelte";
import { ActivityController } from "../activity/activity-controller.svelte";
import { LogsController } from "../activity/logs-controller.svelte";
import { InstanceController } from "../instance/instance-controller.svelte";
import { ProblemsController } from "../problems/problems-controller.svelte";
import { SyncStatusController } from "../sync/sync-status-controller.svelte";
import { DEMO_ACTIVITY, DEMO_FAILED_SYNCHRONIZATIONS, FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { AboutController } from "../settings/about-controller.svelte";
import { SettingsController } from "../settings/settings-controller.svelte";
import { UpdateController } from "../update/update-controller.svelte";
import MainScreen from "./MainScreen.svelte";

const account = { id: 1, kind: "paperlessAi" as const, instanceUrl: "https://paperless.example.com", userId: "2", displayName: "bob" };
const folders = () => new WatchedFoldersController(new FakeDesktopAdapter());
const syncStatus = (fake = new FakeDesktopAdapter()) => new SyncStatusController(fake);
const instance = (fake = new FakeDesktopAdapter()) => new InstanceController(fake);
const problems = (fake = new FakeDesktopAdapter()) => new ProblemsController(fake);
const activity = (fake = new FakeDesktopAdapter()) => new ActivityController(fake);
/** The controllers only Settings, Logs and Info read; every test gets fresh ones. */
const app = (fake = new FakeDesktopAdapter()) => ({
  logs: new LogsController(fake),
  settings: new SettingsController(fake, document.createElement("html")),
  about: new AboutController(fake, async () => ({ rust: [], npm: [] })),
  updates: new UpdateController(fake),
});

describe("MainScreen", () => {
  it("shows the Account's name and Instance URL", async () => {
    await locale.set("en");
    render(MainScreen, { account, folders: folders(), instance: instance(), syncStatus: syncStatus(), problems: problems(), activity: activity(), ...app() });
    expect(screen.getByTestId("account-name")).toHaveTextContent("bob");
    expect(screen.getByTestId("account-instance")).toHaveTextContent("https://paperless.example.com");
    expect(screen.getByText(en.main_signed_in_as)).toBeInTheDocument();
  });

  it("signs out from Settings", async () => {
    await locale.set("en");
    const onSignOut = vi.fn();
    const props = { account, folders: folders(), instance: instance(), syncStatus: syncStatus(), problems: problems(), activity: activity(), ...app(), onSignOut, initialView: "settings" as const };
    const { rerender } = render(MainScreen, props);
    await fireEvent.click(screen.getByRole("button", { name: en.main_sign_out }));
    expect(onSignOut).toHaveBeenCalledOnce();

    await rerender({ ...props, signingOut: true });
    expect(screen.getByRole("button", { name: en.main_sign_out })).toBeDisabled();
  });

  it("shows the Watched Folders section", async () => {
    await locale.set("en");
    render(MainScreen, { account, folders: folders(), instance: instance(), syncStatus: syncStatus(), problems: problems(), activity: activity(), ...app() });
    expect(screen.getByRole("heading", { name: en.folders_title })).toBeInTheDocument();
    expect(await screen.findByTestId("folders-empty")).toBeInTheDocument();
  });

  it("speaks German", async () => {
    await locale.set("de");
    render(MainScreen, { account, folders: folders(), instance: instance(), syncStatus: syncStatus(), problems: problems(), activity: activity(), ...app() });
    expect(screen.getByText(de.main_signed_in_as)).toBeInTheDocument();
  });

  it("opens each view from the sidebar and titles the page with its label", async () => {
    await locale.set("en");
    render(MainScreen, { account, folders: folders(), instance: instance(), syncStatus: syncStatus(), problems: problems(), activity: activity(), ...app() });
    const nav = within(screen.getByRole("navigation", { name: en.nav_label }));
    expect(nav.getAllByRole("button").map((button) => button.textContent?.trim())).toEqual([
      en.nav_sync,
      en.nav_logs,
      en.nav_settings,
      en.nav_info,
    ]);
    expect(nav.getByRole("button", { name: en.nav_sync })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(en.nav_sync);
    expect(screen.getByTestId("sync-view")).toBeInTheDocument();

    await fireEvent.click(nav.getByRole("button", { name: en.nav_logs }));
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(en.nav_logs);
    expect(screen.getByTestId("logs-view")).toBeInTheDocument();
    expect(screen.queryByTestId("sync-view")).not.toBeInTheDocument();
    expect(nav.getByRole("button", { name: en.nav_logs })).toHaveAttribute("aria-current", "page");
    expect(nav.getByRole("button", { name: en.nav_sync })).not.toHaveAttribute("aria-current");

    await fireEvent.click(nav.getByRole("button", { name: en.nav_settings }));
    expect(screen.getByTestId("settings")).toBeInTheDocument();

    await fireEvent.click(nav.getByRole("button", { name: en.nav_info }));
    expect(screen.getByTestId("settings-about")).toBeInTheDocument();
  });

  it("names the views in German", async () => {
    await locale.set("de");
    render(MainScreen, { account, folders: folders(), instance: instance(), syncStatus: syncStatus(), problems: problems(), activity: activity(), ...app() });
    const nav = within(screen.getByRole("navigation", { name: de.nav_label }));
    expect(nav.getAllByRole("button").map((button) => button.textContent?.trim())).toEqual([
      de.nav_sync,
      de.nav_logs,
      de.nav_settings,
      de.nav_info,
    ]);
  });

  it("opens the log folder from Logs and says when it could not", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter();
    const openLogFolder = vi.spyOn(fake, "openLogFolder");
    render(MainScreen, { account, folders: folders(), instance: instance(), syncStatus: syncStatus(), problems: problems(), activity: activity(), ...app(fake), initialView: "logs" });
    await fireEvent.click(screen.getByRole("button", { name: en.logs_files_open }));
    expect(openLogFolder).toHaveBeenCalledOnce();

    fake.failNext("openLogFolder", new Error("no file manager"));
    await fireEvent.click(screen.getByRole("button", { name: en.logs_files_open }));
    expect(await screen.findByTestId("logs-folder-failed")).toHaveTextContent(en.logs_files_failed);
  });

  it("shows the Activity in Logs", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ activity: DEMO_ACTIVITY });
    render(MainScreen, {
      account,
      folders: folders(),
      instance: instance(),
      syncStatus: syncStatus(),
      problems: problems(),
      activity: activity(fake),
      ...app(),
      initialView: "logs",
    });
    expect(screen.getByRole("heading", { name: en.activity_title })).toBeInTheDocument();
    expect(await screen.findAllByTestId("activity-entry")).toHaveLength(DEMO_ACTIVITY.length);
  });

  it("shows the Problems section only while there are Failed Synchronizations", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ failedSynchronizations: DEMO_FAILED_SYNCHRONIZATIONS });
    render(MainScreen, { account, folders: folders(), instance: instance(), syncStatus: syncStatus(), problems: problems(fake), activity: activity(), ...app() });
    expect(await screen.findByRole("heading", { name: /Problems/ })).toBeInTheDocument();
    expect(screen.getAllByTestId("failed-synchronization")).toHaveLength(2);
  });

  it("names the archive mode and warns about http://", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ archiveMode: "builtin" });
    render(MainScreen, { account, folders: folders(), instance: instance(fake), syncStatus: syncStatus(fake), problems: problems(), activity: activity(), ...app() });
    expect(await screen.findByTestId("account-mode")).toHaveTextContent(en.main_mode_builtin);
    expect(screen.queryByTestId("account-not-encrypted")).not.toBeInTheDocument();
  });

  it("names Paperless-ngx with its version", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ instanceKind: "paperlessNgx", instanceVersion: "2.16.3" });
    const ngx = { ...account, kind: "paperlessNgx" as const, instanceUrl: "https://ngx2.example" };
    render(MainScreen, { account: ngx, folders: folders(), instance: instance(fake), syncStatus: syncStatus(fake), problems: problems(), activity: activity(), ...app() });
    expect(await screen.findByTestId("account-mode")).toHaveTextContent("Paperless-ngx 2.16.3");
    expect(screen.getByTestId("account-instance")).toHaveTextContent("https://ngx2.example");
  });

  it("shows Not encrypted for an http:// Instance and the Built-in Archive in German", async () => {
    await locale.set("de");
    const fake = new FakeDesktopAdapter({ archiveMode: "builtin" });
    const plain = { ...account, instanceUrl: "http://192.168.1.20:3000" };
    render(MainScreen, { account: plain, folders: folders(), instance: instance(fake), syncStatus: syncStatus(fake), problems: problems(), activity: activity(), ...app() });
    expect(await screen.findByTestId("account-mode")).toHaveTextContent(de.main_mode_builtin);
    expect(screen.getByTestId("account-not-encrypted")).toHaveTextContent(de.connect_not_encrypted);
  });
});

describe("SyncStatusPanel in the header", () => {
  const renderWith = async (fake: FakeDesktopAdapter, onSignInAgain = vi.fn()) => {
    render(MainScreen, { account, folders: folders(), instance: instance(fake), syncStatus: syncStatus(fake), problems: problems(), activity: activity(), ...app(), onSignInAgain });
    await screen.findByText(en.status_synchronized);
    return onSignInAgain;
  };

  it("shows each overall state with its token colour", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter();
    await renderWith(fake);
    const title = () => screen.getByTestId("sync-status-title");
    expect(title()).toHaveClass("text-success");

    fake.setSyncStatus("synchronizing");
    await screen.findByText(en.status_synchronizing);
    expect(title()).toHaveClass("text-info");

    fake.setSyncStatus("paused");
    await screen.findByText(en.status_paused);
    expect(title()).toHaveClass("text-warn");

    fake.setSyncStatus("offline");
    await screen.findByText(en.status_offline);
    expect(title()).toHaveClass("text-warn");
    expect(screen.getByTestId("sync-offline-hint")).toHaveTextContent(
      "Waiting for paperless.example.com.",
    );

    fake.setSyncStatus("signInRequired");
    await screen.findByText(en.status_sign_in_required);
    expect(title()).toHaveClass("text-danger");
  });

  it("shows n of m, the current file, the rate and what is left while running", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter();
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
    const fake = new FakeDesktopAdapter();
    render(MainScreen, { account, folders: folders(), instance: instance(fake), syncStatus: syncStatus(fake), problems: problems(), activity: activity(), ...app() });
    await screen.findByText(de.status_synchronized);
    fake.setSyncStatus("synchronizing");
    fake.emitSyncProgress({ currentFile: "a.pdf", done: 0, total: 2, bytesPerSecond: 2_500 });
    expect(await screen.findByText("Synchronisiere 1 von 2")).toBeInTheDocument();
    expect(screen.getByTestId("sync-remaining")).toHaveTextContent("noch 2 Dateien");
    expect(screen.getByTestId("sync-rate")).toHaveTextContent("2,5 kB/s");
  });

  it("pauses and resumes with the button", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter();
    await renderWith(fake);
    await fireEvent.click(screen.getByRole("button", { name: en.status_pause }));
    expect(await screen.findByText(en.status_paused)).toBeInTheDocument();
    expect(await fake.getSyncPaused()).toBe(true);

    await fireEvent.click(screen.getByRole("button", { name: en.status_resume }));
    expect(await screen.findByText(en.status_synchronized)).toBeInTheDocument();
    expect(await fake.getSyncPaused()).toBe(false);
  });

  it("offers to sign in again instead of pausing when the key was refused", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter();
    const onSignInAgain = await renderWith(fake);
    fake.setSyncStatus("signInRequired");
    await fireEvent.click(await screen.findByRole("button", { name: en.status_sign_in_again }));
    expect(onSignInAgain).toHaveBeenCalledOnce();
    expect(screen.queryByRole("button", { name: en.status_pause })).not.toBeInTheDocument();
  });

  it("explains why nothing is sent to an http:// address outside the home network", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter();
    await renderWith(fake);
    fake.setSyncStatus("httpRefused");
    expect(await screen.findByTestId("sync-status-title")).toHaveTextContent(en.status_http_refused);
    expect(screen.getByTestId("sync-http-refused-hint")).toHaveTextContent("so nothing is sent");
    expect(screen.getByRole("button", { name: en.status_pause })).toBeInTheDocument();

    await locale.set("de");
    expect(await screen.findByText(de.status_http_refused)).toBeInTheDocument();
    expect(screen.getByTestId("sync-http-refused-hint")).toHaveTextContent("Deshalb wird nichts gesendet");
  });

  it("sends a Paperless-AI that now keeps its archive in Paperless-ngx to the connect screen", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter();
    const onSignInAgain = await renderWith(fake);
    fake.setSyncStatus("companionMode");
    expect(await screen.findByTestId("sync-status-title")).toHaveTextContent(en.status_companion_mode);
    expect(screen.getByTestId("sync-companion-mode")).toHaveTextContent(
      "This Paperless-AI now uses Paperless-ngx as its archive. Sign in to your Paperless-ngx instead.",
    );
    expect(screen.queryByRole("button", { name: en.status_pause })).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: en.status_companion_mode_sign_in }));
    expect(onSignInAgain).toHaveBeenCalledOnce();
  });

  it("names the moved archive in German", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter();
    await renderWith(fake);
    await locale.set("de");
    fake.setSyncStatus("companionMode");
    expect(await screen.findByText(de.status_companion_mode_hint)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Bei Paperless-ngx anmelden" })).toBeInTheDocument();
  });
});
