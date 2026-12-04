import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import type { AvailableUpdate } from "../tauri/desktop-adapter";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import UpdateDialog from "./UpdateDialog.svelte";
import { CHECK_INTERVAL_MS, type Timers, UpdateController } from "./update-controller.svelte";

const UPDATE: AvailableUpdate = { version: "0.2.0", notes: "- Faster scans\n- Tray icon", date: "2026-12-10T08:00:00Z" };

/** Timers a test fires by hand. */
function manualTimers() {
  const handlers = new Map<number, () => void>();
  let next = 1;
  const timers: Timers = {
    setInterval: (handler, ms) => {
      expect(ms).toBe(CHECK_INTERVAL_MS);
      handlers.set(next, handler);
      return next++;
    },
    clearInterval: (id) => handlers.delete(id as number),
  };
  return { timers, fire: () => handlers.forEach((handler) => handler()), count: () => handlers.size };
}

describe("UpdateController", () => {
  it("checks at start and every 24 hours while enabled", async () => {
    const fake = new FakeDesktopAdapter();
    const { timers, fire, count } = manualTimers();
    const controller = new UpdateController(fake, timers);
    let enabled = true;
    const stop = controller.start(() => enabled);
    await waitFor(() => expect(fake.state.updateChecks).toBe(1));
    expect(controller.lastCheck).toBe("current");
    expect(controller.dialogOpen).toBe(false);

    fire();
    await waitFor(() => expect(fake.state.updateChecks).toBe(2));

    enabled = false;
    fire();
    await Promise.resolve();
    expect(fake.state.updateChecks).toBe(2);

    stop();
    expect(count()).toBe(0);
  });

  it("does not check at start when the setting is off", async () => {
    const fake = new FakeDesktopAdapter({ availableUpdate: UPDATE });
    const controller = new UpdateController(fake, manualTimers().timers);
    controller.start(() => false);
    await Promise.resolve();
    expect(fake.state.updateChecks).toBe(0);
  });

  it("opens the dialog for a newer version; Later closes it until the next check", async () => {
    const fake = new FakeDesktopAdapter({ availableUpdate: UPDATE });
    const controller = new UpdateController(fake, manualTimers().timers);
    await controller.check();
    expect(controller.available).toEqual(UPDATE);
    expect(controller.dialogOpen).toBe(true);
    controller.later();
    expect(controller.dialogOpen).toBe(false);
    controller.show();
    expect(controller.dialogOpen).toBe(true);
  });

  it("remembers a failed check without opening anything", async () => {
    const fake = new FakeDesktopAdapter({ availableUpdate: UPDATE, updateCheckFails: true });
    const controller = new UpdateController(fake, manualTimers().timers);
    await controller.check();
    expect(controller.lastCheck).toBe("failed");
    expect(controller.dialogOpen).toBe(false);
  });

  it("pauses Synchronization, downloads with progress, installs and restarts", async () => {
    const fake = new FakeDesktopAdapter({ availableUpdate: UPDATE });
    const controller = new UpdateController(fake, manualTimers().timers);
    await controller.check();
    const percentages: (number | null)[] = [];
    const installing = controller.install();
    expect(controller.installState).toBe("preparing");
    expect(controller.installing).toBe(true);
    controller.later();
    expect(controller.dialogOpen, "Later is not possible while installing").toBe(true);
    await vi.waitFor(() => {
      percentages.push(controller.progress);
      expect(fake.state.updateSteps).toContain("relaunched");
    });
    await installing;
    expect(fake.state.updateSteps).toEqual(["prepared", "installed", "relaunched"]);
    expect(fake.state.syncPaused, "paused before the install").toBe(true);
    expect(controller.progress).toBe(100);
    expect(controller.installState).toBe("installing");
  });

  it("does not install when an upload does not finish, and Synchronization keeps running", async () => {
    const fake = new FakeDesktopAdapter({ availableUpdate: UPDATE, prepareUpdateFails: true });
    const controller = new UpdateController(fake, manualTimers().timers);
    await controller.check();
    await controller.install();
    expect(controller.installState).toBe("error");
    expect(controller.installError).toBe("uploadsRunning");
    expect(fake.state.updateSteps).toEqual(["abandoned"]);
    expect(fake.state.syncPaused).toBe(false);
  });

  it("resumes Synchronization when the download fails, and can try again", async () => {
    const fake = new FakeDesktopAdapter({ availableUpdate: UPDATE, updateInstallFails: true });
    const controller = new UpdateController(fake, manualTimers().timers);
    await controller.check();
    await controller.install();
    expect(controller.installError).toBe("installFailed");
    expect(fake.state.updateSteps).toEqual(["prepared", "abandoned"]);
    expect(fake.state.syncPaused).toBe(false);

    fake.state.updateInstallFails = false;
    await controller.install();
    expect(controller.installError).toBeNull();
    expect(fake.state.updateSteps.slice(-3)).toEqual(["prepared", "installed", "relaunched"]);
  });

  it("keeps a paused Synchronization paused after a failed install", async () => {
    const fake = new FakeDesktopAdapter({ availableUpdate: UPDATE, updateInstallFails: true, syncPaused: true });
    const controller = new UpdateController(fake, manualTimers().timers);
    await controller.check();
    await controller.install();
    expect(fake.state.syncPaused).toBe(true);
  });
});

describe("UpdateDialog", () => {
  async function renderDialog(fake: FakeDesktopAdapter) {
    const controller = new UpdateController(fake, manualTimers().timers);
    await controller.check();
    render(UpdateDialog, { controller });
    return controller;
  }

  it("shows version and notes with Install and restart and Later", async () => {
    await locale.set("en");
    const controller = await renderDialog(new FakeDesktopAdapter({ availableUpdate: UPDATE }));
    const dialog = screen.getByRole("dialog", { name: en.update_title });
    expect(dialog).toHaveAccessibleDescription("Version 0.2.0");
    expect(within(dialog).getByTestId("update-notes")).toHaveTextContent("- Faster scans - Tray icon");
    expect(within(dialog).getByText(en.update_sync_hint)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: en.update_later })).toHaveFocus();

    await fireEvent.keyDown(window, { key: "Escape" });
    expect(controller.dialogOpen).toBe(false);
  });

  it("installs from the dialog and shows the progress", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ availableUpdate: UPDATE, latencyMs: 20 });
    await renderDialog(fake);
    await fireEvent.click(screen.getByRole("button", { name: en.update_install }));
    expect(await screen.findByText(en.update_preparing)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: en.update_later })).toBeDisabled();
    expect(await screen.findByRole("progressbar")).toBeInTheDocument();
    expect(await screen.findByText(en.update_installing)).toBeInTheDocument();
    await waitFor(() => expect(fake.state.updateSteps).toContain("relaunched"));
  });

  it("explains a failed install in German and offers to try again", async () => {
    await locale.set("de");
    const fake = new FakeDesktopAdapter({ availableUpdate: { ...UPDATE, notes: "" }, prepareUpdateFails: true });
    await renderDialog(fake);
    expect(screen.queryByTestId("update-notes")).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: de.update_install }));
    expect(await screen.findByTestId("update-error")).toHaveTextContent(de.update_error_uploads);
    expect(screen.getByRole("button", { name: de.update_retry })).toBeEnabled();
  });
});
