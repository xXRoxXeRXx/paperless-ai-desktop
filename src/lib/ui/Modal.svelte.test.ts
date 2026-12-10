import { fireEvent, render, screen } from "@testing-library/svelte";
import { createRawSnippet } from "svelte";
import { locale } from "svelte-i18n";
import { beforeEach, describe, expect, it, vi } from "vitest";
import AccountChangeDialog from "#lib/app/AccountChangeDialog.svelte";
import FolderDialog from "#lib/folders/RemoveFolderDialog.svelte";
import en from "#lib/i18n/en.json";
import SignOutDialog from "#lib/settings/SignOutDialog.svelte";
import { DEMO_WATCHED_FOLDERS, FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import UpdateDialog from "#lib/update/UpdateDialog.svelte";
import { UpdateController } from "../update/update-controller.svelte";
import Modal from "./Modal.svelte";

const html = (markup: string) => createRawSnippet(() => ({ render: () => markup }));

function renderModal(props: { busy?: boolean; role?: "dialog" | "alertdialog" } = {}) {
  const onCancel = vi.fn();
  render(Modal, {
    title: html("<span>Remove it?</span>"),
    children: html('<p id="modal-text">It goes away.</p>'),
    footer: html('<div><button type="button">First</button><button type="button" data-autofocus>Keep</button></div>'),
    describedBy: "modal-text",
    onCancel,
    ...props,
  });
  return onCancel;
}

describe("Modal", () => {
  it("is a modal dialog labelled by its title and described by its text", () => {
    renderModal({ role: "alertdialog" });
    const dialog = screen.getByRole("alertdialog", { name: "Remove it?" });
    expect(dialog).toHaveAttribute("aria-modal", "true");
    expect(dialog).toHaveAccessibleDescription("It goes away.");
    expect(screen.getByRole("heading", { name: "Remove it?" })).toBeInTheDocument();
    // The backdrop's colour is the token from app.css.
    expect(screen.getByTestId("modal-backdrop")).toHaveClass("bg-backdrop");
  });

  it("focuses the safe answer, not the first button", () => {
    renderModal();
    expect(screen.getByRole("button", { name: "Keep" })).toHaveFocus();
  });

  it("cancels on Escape, but not while busy, and ignores other keys", async () => {
    const onCancel = renderModal();
    await fireEvent.keyDown(window, { key: "Enter" });
    expect(onCancel).not.toHaveBeenCalled();
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(onCancel).toHaveBeenCalledOnce();

    document.body.innerHTML = "";
    const busyCancel = renderModal({ busy: true });
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(busyCancel).not.toHaveBeenCalled();
  });
});

describe("the dialogs built on Modal", () => {
  beforeEach(async () => {
    await locale.set("en");
  });

  /** Renders a dialog; `cancelled()` says whether it was cancelled. */
  type Opened = { cancelled: () => boolean; role: "dialog" | "alertdialog"; title: string; safe: string };
  const dialogs: Record<string, (busy: boolean) => Promise<Opened>> = {
    AccountChangeDialog: async (busy) => {
      const onCancel = vi.fn();
      const account = { kind: "paperlessAi" as const, instanceUrl: "https://a.example", userId: "2", displayName: "bob" };
      render(AccountChangeDialog, { account, busy, failed: false, onConfirm: vi.fn(), onCancel });
      return { cancelled: () => onCancel.mock.calls.length > 0, role: "alertdialog", title: en.account_change_title, safe: en.account_change_cancel };
    },
    RemoveFolderDialog: async (busy) => {
      const onCancel = vi.fn();
      render(FolderDialog, { folder: DEMO_WATCHED_FOLDERS[0], instance: "Paperless-ngx", busy, onConfirm: vi.fn(), onCancel });
      return { cancelled: () => onCancel.mock.calls.length > 0, role: "alertdialog", title: en.folders_remove_title, safe: en.folders_remove_cancel };
    },
    SignOutDialog: async () => {
      const onCancel = vi.fn();
      render(SignOutDialog, { onConfirm: vi.fn(), onCancel });
      return { cancelled: () => onCancel.mock.calls.length > 0, role: "alertdialog", title: en.sign_out_ngx_title, safe: en.sign_out_ngx_cancel };
    },
    UpdateDialog: async (busy) => {
      const timers = { setInterval: () => 0, clearInterval: () => {} };
      const controller = new UpdateController(new FakeDesktopAdapter({ availableUpdate: { version: "0.2.0", notes: "", date: null } }), timers);
      await controller.check();
      if (busy) Object.defineProperty(controller, "installing", { get: () => true });
      render(UpdateDialog, { controller });
      return { cancelled: () => !controller.dialogOpen, role: "dialog", title: en.update_title, safe: en.update_later };
    },
  };

  for (const [name, open] of Object.entries(dialogs)) {
    it(`${name}: a labelled modal that focuses the safe answer and cancels on Escape`, async () => {
      const dialog = await open(false);
      const element = screen.getByRole(dialog.role, { name: dialog.title });
      expect(element).toHaveAttribute("aria-modal", "true");
      expect(screen.getByRole("button", { name: dialog.safe })).toHaveFocus();
      expect(dialog.cancelled()).toBe(false);
      await fireEvent.keyDown(window, { key: "Escape" });
      expect(dialog.cancelled()).toBe(true);
    });
  }

  for (const name of ["AccountChangeDialog", "RemoveFolderDialog", "UpdateDialog"]) {
    it(`${name}: Escape does nothing while busy`, async () => {
      const dialog = await dialogs[name](true);
      await fireEvent.keyDown(window, { key: "Escape" });
      expect(dialog.cancelled()).toBe(false);
    });
  }
});
