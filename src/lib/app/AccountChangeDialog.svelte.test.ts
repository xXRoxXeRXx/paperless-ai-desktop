import { fireEvent, render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { beforeEach, describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import AccountChangeDialog from "./AccountChangeDialog.svelte";

const account = { kind: "paperlessAi" as const, instanceUrl: "https://paperless.example.com", userId: "2", displayName: "bob" };

function setup(props: { busy?: boolean; failed?: boolean } = {}) {
  const onConfirm = vi.fn();
  const onCancel = vi.fn();
  render(AccountChangeDialog, { account, busy: false, failed: false, onConfirm, onCancel, ...props });
  return { onConfirm, onCancel };
}

describe("AccountChangeDialog", () => {
  beforeEach(async () => {
    await locale.set("en");
  });

  it("asks the question with the Account and focuses Cancel", () => {
    setup();
    const dialog = screen.getByRole("alertdialog", { name: en.account_change_title });
    expect(dialog).toHaveTextContent("bob");
    expect(dialog).toHaveTextContent("https://paperless.example.com");
    expect(screen.getByRole("button", { name: en.account_change_cancel })).toHaveFocus();
  });

  it("confirms and cancels", async () => {
    const { onConfirm, onCancel } = setup();
    await fireEvent.click(screen.getByRole("button", { name: en.account_change_confirm }));
    expect(onConfirm).toHaveBeenCalledOnce();
    await fireEvent.click(screen.getByRole("button", { name: en.account_change_cancel }));
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(onCancel).toHaveBeenCalledTimes(2);
  });

  it("disables both answers while busy and shows a failed reset", () => {
    const { onCancel } = setup({ busy: true, failed: true });
    expect(screen.getByRole("button", { name: en.account_change_confirm })).toBeDisabled();
    expect(screen.getByRole("button", { name: en.account_change_cancel })).toBeDisabled();
    expect(screen.getByRole("alert")).toHaveTextContent(en.account_change_failed);
    void fireEvent.keyDown(window, { key: "Escape" });
    expect(onCancel).not.toHaveBeenCalled();
  });

  it("speaks German", async () => {
    await locale.set("de");
    setup();
    expect(screen.getByRole("alertdialog", { name: de.account_change_title })).toBeInTheDocument();
  });
});
