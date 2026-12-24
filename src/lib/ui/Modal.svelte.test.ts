import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { createRawSnippet } from "svelte";
import { locale } from "svelte-i18n";
import { beforeEach, describe, expect, it, vi } from "vitest";
import FolderDialog from "#lib/folders/RemoveFolderDialog.svelte";
import en from "#lib/i18n/en.json";
import RemoveAccountDialog from "#lib/accounts/RemoveAccountDialog.svelte";
import SignOutDialog from "#lib/accounts/SignOutDialog.svelte";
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

  it("opens as a native modal, which keeps focus and clicks off the page behind it", () => {
    const showModal = vi.spyOn(HTMLDialogElement.prototype, "showModal");
    renderModal();
    expect(showModal).toHaveBeenCalledOnce();
    expect(showModal.mock.contexts[0]).toBe(screen.getByRole("dialog"));
    showModal.mockRestore();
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

    cleanup();
    const busyCancel = renderModal({ busy: true });
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(busyCancel).not.toHaveBeenCalled();
  });
});

describe("Modal over another one", () => {
  it("lets Escape cancel only the dialog on top, one at a time", async () => {
    const below = renderModal();
    const onTop = vi.fn();
    const label = html("<span>Update</span>");
    const top = render(Modal, { title: label, footer: label, onCancel: onTop });
    // Closes at once, as a dialog can between two listeners of one key press.
    onTop.mockImplementation(() => top.unmount());
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(onTop).toHaveBeenCalledOnce();
    expect(below).not.toHaveBeenCalled();
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(below).toHaveBeenCalledOnce();
  });

  it("keeps Escape from the one below while the one on top is busy", async () => {
    const below = renderModal();
    const onTop = renderModal({ busy: true });
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(onTop).not.toHaveBeenCalled();
    expect(below).not.toHaveBeenCalled();
  });
});

describe("the dialogs built on Modal", () => {
  beforeEach(async () => {
    await locale.set("en");
  });

  /** Renders a dialog; `cancelled()` says whether it was cancelled. */
  type Opened = { cancelled: () => boolean; role: "dialog" | "alertdialog"; title: string; safe: string };
  const dialogs: Record<string, (busy: boolean) => Promise<Opened>> = {
    RemoveFolderDialog: async (busy) => {
      const onCancel = vi.fn();
      render(FolderDialog, { folder: DEMO_WATCHED_FOLDERS[0], instance: "Paperless-ngx", busy, onConfirm: vi.fn(), onCancel });
      return { cancelled: () => onCancel.mock.calls.length > 0, role: "alertdialog", title: en.folders_remove_title, safe: en.folders_remove_cancel };
    },
    RemoveAccountDialog: async (busy) => {
      const onCancel = vi.fn();
      const account = { id: 1, kind: "paperlessAi", instanceUrl: "https://a.example", userId: "1", displayName: "Anna", name: "Private" } as const;
      render(RemoveAccountDialog, { account, busy, onConfirm: vi.fn(), onCancel });
      const title = en.remove_account_title.replace("{name}", "Private");
      return { cancelled: () => onCancel.mock.calls.length > 0, role: "alertdialog", title, safe: en.remove_account_cancel };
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

  for (const name of ["RemoveFolderDialog", "RemoveAccountDialog", "UpdateDialog"]) {
    it(`${name}: Escape does nothing while busy`, async () => {
      const dialog = await dialogs[name](true);
      await fireEvent.keyDown(window, { key: "Escape" });
      expect(dialog.cancelled()).toBe(false);
    });
  }
});
