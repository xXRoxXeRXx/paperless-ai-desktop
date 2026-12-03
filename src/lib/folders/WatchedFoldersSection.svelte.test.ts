import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import type { WatchedFolder } from "../tauri/desktop-adapter";
import { WatchedFoldersController } from "./watched-folders-controller.svelte";
import WatchedFoldersSection from "./WatchedFoldersSection.svelte";

const paperless: WatchedFolder = {
  id: 1,
  path: "/home/anna/Documents/Paperless",
  counts: { synchronized: 12, duplicate: 1, failed: 2, pending: 3 },
};

function setup(initial: ConstructorParameters<typeof FakeDesktopAdapter>[0] = {}) {
  const fake = new FakeDesktopAdapter({ watchedFolders: [paperless], ...initial });
  const controller = new WatchedFoldersController(fake);
  render(WatchedFoldersSection, { controller });
  return { fake, controller };
}

describe("WatchedFoldersSection", () => {
  it("lists the folders with path and counts", async () => {
    await locale.set("en");
    setup();
    const row = await screen.findByTestId("watched-folder");
    expect(within(row).getByTestId("folder-path")).toHaveTextContent(paperless.path);
    expect(within(row).getByTestId("folder-count-synchronized")).toHaveTextContent(`${en.folders_count_synchronized} 12`);
    expect(within(row).getByTestId("folder-count-duplicate")).toHaveTextContent(`${en.folders_count_duplicate} 1`);
    expect(within(row).getByTestId("folder-count-failed")).toHaveTextContent(`${en.folders_count_failed} 2`);
    expect(within(row).getByTestId("folder-count-pending")).toHaveTextContent(`${en.folders_count_pending} 3`);
  });

  it("shows an empty state", async () => {
    await locale.set("en");
    setup({ watchedFolders: [] });
    expect(await screen.findByTestId("folders-empty")).toHaveTextContent(en.folders_empty);
  });

  it("adds the picked folder", async () => {
    await locale.set("en");
    setup({ pickedFolder: "/home/anna/Scans" });
    await screen.findByTestId("watched-folder");
    await fireEvent.click(screen.getByRole("button", { name: en.folders_add }));
    await waitFor(() => expect(screen.getAllByTestId("watched-folder")).toHaveLength(2));
    expect(screen.getByText("/home/anna/Scans")).toBeInTheDocument();
  });

  it("shows the overlap refusal", async () => {
    await locale.set("en");
    setup({ pickedFolder: "/home/anna/Documents/Paperless/Inbox" });
    await screen.findByTestId("watched-folder");
    await fireEvent.click(screen.getByRole("button", { name: en.folders_add }));
    const problem = await screen.findByTestId("folders-problem");
    expect(problem).toHaveTextContent(
      "“/home/anna/Documents/Paperless/Inbox” lies inside the watched folder “/home/anna/Documents/Paperless”.",
    );
    await fireEvent.click(within(problem).getByRole("button", { name: en.folders_dismiss }));
    expect(screen.queryByTestId("folders-problem")).not.toBeInTheDocument();
  });

  it("asks before removing and says that nothing is deleted", async () => {
    await locale.set("en");
    const { fake } = setup();
    await screen.findByTestId("watched-folder");

    await fireEvent.click(screen.getByRole("button", { name: `Remove ${paperless.path}` }));
    const dialog = screen.getByRole("alertdialog");
    expect(dialog).toHaveTextContent(en.folders_remove_text);
    expect(within(dialog).getByRole("button", { name: en.folders_remove_cancel })).toHaveFocus();

    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(fake.state.watchedFolders).toHaveLength(1);

    await fireEvent.click(screen.getByRole("button", { name: `Remove ${paperless.path}` }));
    await fireEvent.click(screen.getByRole("button", { name: en.folders_remove_confirm }));
    expect(await screen.findByTestId("folders-empty")).toBeInTheDocument();
    expect(fake.state.watchedFolders).toEqual([]);
  });

  it("speaks German", async () => {
    await locale.set("de");
    setup({ pickedFolder: "/home/anna/Documents/Paperless" });
    await screen.findByTestId("watched-folder");
    expect(screen.getByText(de.folders_title)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: de.folders_add }));
    expect(await screen.findByTestId("folders-problem")).toHaveTextContent(
      "„/home/anna/Documents/Paperless“ ist bereits ein überwachter Ordner.",
    );
  });

  it("warns in Companion Mode with the exact Paperless-ngx setting", async () => {
    await locale.set("en");
    const { fake } = setup({ archiveMode: "paperless", pickedFolder: "/home/anna/Scans" });
    await screen.findByTestId("watched-folder");
    await fireEvent.click(screen.getByRole("button", { name: en.folders_add }));

    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent(en.companion_warning_text);
    expect(within(dialog).getByTestId("companion-warning-setting")).toHaveTextContent(
      "PAPERLESS_CONSUMER_DELETE_DUPLICATES=true",
    );
    expect(within(dialog).getByTestId("companion-warning-path")).toHaveTextContent("/home/anna/Scans");
    expect(within(dialog).getByRole("button", { name: en.companion_warning_cancel })).toHaveFocus();

    await fireEvent.click(within(dialog).getByRole("button", { name: en.companion_warning_cancel }));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(fake.state.watchedFolders).toHaveLength(1);

    await fireEvent.click(screen.getByRole("button", { name: en.folders_add }));
    const again = await screen.findByRole("alertdialog");
    await fireEvent.click(within(again).getByRole("checkbox", { name: en.companion_warning_dont_show }));
    await fireEvent.click(within(again).getByRole("button", { name: en.companion_warning_confirm }));
    await waitFor(() => expect(screen.getAllByTestId("watched-folder")).toHaveLength(2));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(fake.state.companionWarningDismissed).toBe(true);
  });

  it("shows no warning in the Built-in Archive", async () => {
    await locale.set("en");
    setup({ archiveMode: "builtin", pickedFolder: "/home/anna/Scans" });
    await screen.findByTestId("watched-folder");
    await fireEvent.click(screen.getByRole("button", { name: en.folders_add }));
    await waitFor(() => expect(screen.getAllByTestId("watched-folder")).toHaveLength(2));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });

  it("warns in German", async () => {
    await locale.set("de");
    setup({ archiveMode: "paperless", pickedFolder: "/home/anna/Scans" });
    await screen.findByTestId("watched-folder");
    await fireEvent.click(screen.getByRole("button", { name: de.folders_add }));
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent(de.companion_warning_title);
    expect(within(dialog).getByRole("button", { name: de.companion_warning_confirm })).toBeInTheDocument();
  });
});
