import { fireEvent, render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { WatchedFoldersController } from "../folders/watched-folders-controller.svelte";
import { ActivityController } from "../activity/activity-controller.svelte";
import { ProblemsController } from "../problems/problems-controller.svelte";
import { SyncStatusController } from "../sync/sync-status-controller.svelte";
import { DEMO_ACTIVITY, DEMO_FAILED_SYNCHRONIZATIONS, FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import MainScreen from "./MainScreen.svelte";

const account = { instanceUrl: "https://paperless.example.com", userId: "2", displayName: "bob" };
const folders = () => new WatchedFoldersController(new FakeDesktopAdapter());
const syncStatus = (fake = new FakeDesktopAdapter()) => new SyncStatusController(fake);
const problems = (fake = new FakeDesktopAdapter()) => new ProblemsController(fake);
const activity = (fake = new FakeDesktopAdapter()) => new ActivityController(fake);

describe("MainScreen", () => {
  it("shows the Account's name and Instance URL", async () => {
    await locale.set("en");
    render(MainScreen, { account, folders: folders(), syncStatus: syncStatus(), problems: problems(), activity: activity() });
    expect(screen.getByTestId("account-name")).toHaveTextContent("bob");
    expect(screen.getByTestId("account-instance")).toHaveTextContent("https://paperless.example.com");
    expect(screen.getByText(en.main_signed_in_as)).toBeInTheDocument();
  });

  it("signs out from the header", async () => {
    await locale.set("en");
    const onSignOut = vi.fn();
    const props = { account, folders: folders(), syncStatus: syncStatus(), problems: problems(), activity: activity(), onSignOut };
    const { rerender } = render(MainScreen, props);
    await fireEvent.click(screen.getByRole("button", { name: en.main_sign_out }));
    expect(onSignOut).toHaveBeenCalledOnce();

    await rerender({ ...props, signingOut: true });
    expect(screen.getByRole("button", { name: en.main_sign_out })).toBeDisabled();
  });

  it("shows the Watched Folders section", async () => {
    await locale.set("en");
    render(MainScreen, { account, folders: folders(), syncStatus: syncStatus(), problems: problems(), activity: activity() });
    expect(screen.getByRole("heading", { name: en.folders_title })).toBeInTheDocument();
    expect(await screen.findByTestId("folders-empty")).toBeInTheDocument();
  });

  it("speaks German", async () => {
    await locale.set("de");
    render(MainScreen, { account, folders: folders(), syncStatus: syncStatus(), problems: problems(), activity: activity() });
    expect(screen.getByText(de.main_signed_in_as)).toBeInTheDocument();
  });

  it("opens the settings", async () => {
    await locale.set("en");
    const onOpenSettings = vi.fn();
    render(MainScreen, {
      account,
      folders: folders(),
      syncStatus: syncStatus(),
      problems: problems(),
      activity: activity(),
      onOpenSettings,
    });
    await fireEvent.click(screen.getByRole("button", { name: en.settings_open }));
    expect(onOpenSettings).toHaveBeenCalledOnce();
  });

  it("shows the Activity section after the Watched Folders", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ activity: DEMO_ACTIVITY });
    render(MainScreen, {
      account,
      folders: folders(),
      syncStatus: syncStatus(),
      problems: problems(),
      activity: activity(fake),
    });
    expect(screen.getByRole("heading", { name: en.activity_title })).toBeInTheDocument();
    expect(await screen.findAllByTestId("activity-entry")).toHaveLength(DEMO_ACTIVITY.length);
  });

  it("shows the Problems section only while there are Failed Synchronizations", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ failedSynchronizations: DEMO_FAILED_SYNCHRONIZATIONS });
    render(MainScreen, { account, folders: folders(), syncStatus: syncStatus(), problems: problems(fake), activity: activity() });
    expect(await screen.findByRole("heading", { name: /Problems/ })).toBeInTheDocument();
    expect(screen.getAllByTestId("failed-synchronization")).toHaveLength(2);
  });

  it("names the archive mode and warns about http://", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ archiveMode: "builtin" });
    render(MainScreen, { account, folders: folders(), syncStatus: syncStatus(fake), problems: problems(), activity: activity() });
    expect(await screen.findByTestId("account-mode")).toHaveTextContent(en.main_mode_builtin);
    expect(screen.queryByTestId("account-not-encrypted")).not.toBeInTheDocument();
  });

  it("shows Not encrypted for an http:// Instance and companion mode in German", async () => {
    await locale.set("de");
    const fake = new FakeDesktopAdapter({ archiveMode: "paperless" });
    const plain = { ...account, instanceUrl: "http://192.168.1.20:3000" };
    render(MainScreen, { account: plain, folders: folders(), syncStatus: syncStatus(fake), problems: problems(), activity: activity() });
    expect(await screen.findByTestId("account-mode")).toHaveTextContent(de.main_mode_companion);
    expect(screen.getByTestId("account-not-encrypted")).toHaveTextContent(de.connect_not_encrypted);
  });
});

describe("SyncStatusPanel in the header", () => {
  const renderWith = async (fake: FakeDesktopAdapter, onSignOut = vi.fn()) => {
    render(MainScreen, { account, folders: folders(), syncStatus: syncStatus(fake), problems: problems(), activity: activity(), onSignOut });
    await screen.findByText(en.status_synchronized);
    return onSignOut;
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
    render(MainScreen, { account, folders: folders(), syncStatus: syncStatus(fake), problems: problems(), activity: activity() });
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
    expect(fake.state.syncPaused).toBe(true);

    await fireEvent.click(screen.getByRole("button", { name: en.status_resume }));
    expect(await screen.findByText(en.status_synchronized)).toBeInTheDocument();
    expect(fake.state.syncPaused).toBe(false);
  });

  it("offers to sign in again instead of pausing when the key was refused", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter();
    const onSignOut = await renderWith(fake);
    fake.setSyncStatus("signInRequired");
    await fireEvent.click(await screen.findByRole("button", { name: en.status_sign_in_again }));
    expect(onSignOut).toHaveBeenCalledOnce();
    expect(screen.queryByRole("button", { name: en.status_pause })).not.toBeInTheDocument();
  });
});
