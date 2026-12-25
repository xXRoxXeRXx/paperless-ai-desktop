import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { DEMO_ACCOUNTS } from "../tauri/demo-accounts";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import type { InstanceKind, WatchedFolder } from "../tauri/desktop-adapter";
import { WatchedFoldersController } from "./watched-folders-controller.svelte";
import WatchedFoldersSection from "./WatchedFoldersSection.svelte";

const paperless: WatchedFolder = {
  id: 1,
  path: "/home/anna/Documents/Paperless",
  exclusionPatterns: [],
  tag: null,
  tagRefused: false,
  counts: { synchronized: 12, duplicate: 1, failed: 2, pending: 3 },
  available: true,
};

function setup(
  initial: ConstructorParameters<typeof FakeDesktopAdapter>[0] = {},
  instanceKind: InstanceKind = "paperlessAi",
) {
  const fake = new FakeDesktopAdapter({ watchedFolders: [paperless], ...initial });
  const controller = new WatchedFoldersController(fake);
  render(WatchedFoldersSection, { controller, instanceKind });
  return { fake, controller };
}

/** Confirms the add dialog with the tag it offers. */
async function confirmTag() {
  const dialog = await screen.findByTestId("add-folder-dialog");
  await fireEvent.submit(dialog.querySelector("form")!);
}

/** `text` with `{instance}` filled in. */
function named(text: string, instance: string): string {
  return text.replace("{instance}", instance);
}

function renderEmpty(instanceKind: InstanceKind) {
  const controller = new WatchedFoldersController(new FakeDesktopAdapter({ watchedFolders: [] }));
  return render(WatchedFoldersSection, { controller, instanceKind });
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

  it("explains a folder another Account watches in both languages, per kind of Instance", async () => {
    for (const [lang, copy] of [["de", de], ["en", en]] as const) {
      await locale.set(lang);
      for (const [kind, effect, other] of [
        ["paperlessAi", copy.shared_folders_effect_ai, 1],
        ["paperlessNgx", copy.shared_folders_effect_ngx, 2],
      ] as const) {
        const fake = new FakeDesktopAdapter({ accounts: DEMO_ACCOUNTS });
        if (kind === "paperlessAi") await fake.signInWithApiKey({ url: "https://paperless.example.com", apiKey: "pai_demo_bob" });
        else await fake.signInWithApiToken({ url: "https://ngx.example.com", apiToken: "ngx_demo_bob" });
        const [{ path }] = await fake.forAccount(other).listWatchedFolders();
        fake.setPickedFolder(path);
        const { unmount } = render(WatchedFoldersSection, {
          controller: new WatchedFoldersController(fake.forAccount(5)),
          instanceKind: kind,
        });

        await fireEvent.click(await screen.findByRole("button", { name: copy.folders_add }));
        const dialog = await screen.findByRole("alertdialog", { name: copy.shared_folders_title });
        expect(dialog).toHaveTextContent(effect);
        expect(within(dialog).getByTestId("shared-folder")).toHaveTextContent(path);
        const cancel = within(dialog).getByRole("button", { name: copy.shared_folders_cancel });
        expect(cancel).toHaveFocus();
        await fireEvent.click(cancel);
        expect(screen.queryByTestId("shared-folders-dialog")).not.toBeInTheDocument();
        expect(screen.queryByTestId("watched-folder")).not.toBeInTheDocument();

        await fireEvent.click(screen.getByRole("button", { name: copy.folders_add }));
        await fireEvent.click(await screen.findByRole("button", { name: copy.shared_folders_add }));
        await confirmTag();
        expect(await screen.findByTestId("folder-path")).toHaveTextContent(path);
        await waitFor(() => expect(screen.queryByTestId("shared-folders-dialog")).not.toBeInTheDocument());
        unmount();
      }
    }
  });

  it("shows an empty state naming the kind of Instance", async () => {
    for (const [instanceKind, instance] of [
      ["paperlessAi", "Paperless-AI"],
      ["paperlessNgx", "Paperless-ngx"],
    ] as const) {
      for (const [lang, messages] of [
        ["en", en],
        ["de", de],
      ] as const) {
        await locale.set(lang);
        const { unmount } = renderEmpty(instanceKind);
        const empty = await screen.findByTestId("folders-empty");
        expect(empty).toHaveTextContent(named(messages.folders_empty, instance));
        if (instanceKind === "paperlessNgx") expect(empty).not.toHaveTextContent("Paperless-AI");
        unmount();
      }
    }
    await locale.set("en");
  });

  it("tells a Paperless-ngx Account that removing keeps its Documents in Paperless-ngx", async () => {
    await locale.set("en");
    setup({}, "paperlessNgx");
    await screen.findByTestId("watched-folder");
    await fireEvent.click(screen.getByRole("button", { name: `Settings for ${paperless.path}` }));
    expect(await screen.findByText(named(en.exclusions_hint, "Paperless-ngx"))).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: en.folder_settings_close }));
    await fireEvent.click(screen.getByRole("button", { name: `Remove ${paperless.path}` }));
    const dialog = await screen.findByTestId("remove-folder-dialog");
    expect(dialog).toHaveTextContent(named(en.folders_remove_text, "Paperless-ngx"));
    expect(dialog).not.toHaveTextContent("Paperless-AI");
  });

  it("adds the picked folder", async () => {
    await locale.set("en");
    setup({ pickedFolder: "/home/anna/Scans" });
    await screen.findByTestId("watched-folder");
    await fireEvent.click(screen.getByRole("button", { name: en.folders_add }));
    await confirmTag();
    await waitFor(() => expect(screen.getAllByTestId("watched-folder")).toHaveLength(2));
    await waitFor(() => expect(screen.queryByTestId("add-folder-dialog")).not.toBeInTheDocument());
    expect(screen.getByText("/home/anna/Scans")).toBeInTheDocument();
    expect(screen.getByTestId("folder-tag")).toHaveTextContent("Tag: Paperless Desktop");
  });

  it("asks for the tag, and Cancel adds nothing", async () => {
    await locale.set("en");
    const { fake } = setup({ pickedFolder: "/home/anna/Scans" });
    await screen.findByTestId("watched-folder");
    await fireEvent.click(screen.getByRole("button", { name: en.folders_add }));
    const dialog = await screen.findByRole("dialog", { name: en.folders_add });
    expect(dialog).toHaveTextContent("/home/anna/Scans");
    expect(dialog).toHaveTextContent(en.folder_tag_hint.replaceAll("{instance}", "Paperless-AI"));
    const input = within(dialog).getByLabelText(en.folder_tag_label);
    expect(input).toHaveValue("Paperless Desktop");
    expect(input).toHaveFocus();

    await fireEvent.input(input, { target: { value: "a,b" } });
    await fireEvent.submit(input.closest("form")!);
    expect(await screen.findByTestId("folder-tag-problem")).toHaveTextContent(en.folder_tag_refused_comma);
    await fireEvent.click(within(dialog).getByRole("button", { name: en.folders_remove_cancel }));
    expect(screen.queryByTestId("add-folder-dialog")).not.toBeInTheDocument();
    expect(await fake.listWatchedFolders()).toHaveLength(1);
  });

  it("changes the tag in the folder's settings and says when the Instance refused it", async () => {
    await locale.set("en");
    setup({ watchedFolders: [{ ...paperless, tag: "Scan", tagRefused: true }] }, "paperlessNgx");
    const row = await screen.findByTestId("watched-folder");
    expect(within(row).getByTestId("folder-tag")).toHaveTextContent("Tag: Scan");
    expect(within(row).getByTestId("folder-tag-refused")).toHaveTextContent(named(en.folder_tag_not_set, "Paperless-ngx"));

    await fireEvent.click(screen.getByRole("button", { name: `Settings for ${paperless.path}` }));
    const input = screen.getByLabelText(en.folder_tag_label);
    const save = screen.getByRole("button", { name: en.folder_tag_save });
    expect(input).toHaveValue("Scan");
    expect(save).toBeDisabled();
    await fireEvent.input(input, { target: { value: "Letter" } });
    await fireEvent.click(save);
    await waitFor(() => expect(within(row).getByTestId("folder-tag")).toHaveTextContent("Tag: Letter"));
    expect(within(row).queryByTestId("folder-tag-refused")).not.toBeInTheDocument();
  });

  it("shows the overlap refusal", async () => {
    await locale.set("en");
    setup({ pickedFolder: "/home/anna/Documents/Paperless/Inbox" });
    await screen.findByTestId("watched-folder");
    await fireEvent.click(screen.getByRole("button", { name: en.folders_add }));
    await confirmTag();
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
    expect(dialog).toHaveTextContent(named(en.folders_remove_text, "Paperless-AI"));
    expect(within(dialog).getByRole("button", { name: en.folders_remove_cancel })).toHaveFocus();

    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(await fake.listWatchedFolders()).toHaveLength(1);

    await fireEvent.click(screen.getByRole("button", { name: `Remove ${paperless.path}` }));
    await fireEvent.click(screen.getByRole("button", { name: en.folders_remove_confirm }));
    expect(await screen.findByTestId("folders-empty")).toBeInTheDocument();
    expect(await fake.listWatchedFolders()).toEqual([]);
  });

  it("speaks German", async () => {
    await locale.set("de");
    setup({ pickedFolder: "/home/anna/Documents/Paperless" });
    await screen.findByTestId("watched-folder");
    expect(screen.getByText(de.folders_title)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: de.folders_add }));
    await confirmTag();
    expect(await screen.findByTestId("folders-problem")).toHaveTextContent(
      "„/home/anna/Documents/Paperless“ ist bereits ein überwachter Ordner.",
    );
  });

  it("adds a picked folder without asking first", async () => {
    await locale.set("en");
    setup({ archiveMode: "builtin", pickedFolder: "/home/anna/Scans" });
    await screen.findByTestId("watched-folder");
    await fireEvent.click(screen.getByRole("button", { name: en.folders_add }));
    await confirmTag();
    await waitFor(() => expect(screen.getAllByTestId("watched-folder")).toHaveLength(2));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });

  it("edits the Exclusion Patterns of a folder", async () => {
    await locale.set("en");
    const { fake } = setup();
    await screen.findByTestId("watched-folder");
    expect(screen.queryByTestId("folder-exclusions")).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: `Settings for ${paperless.path}` }));

    const editor = screen.getByRole("dialog", { name: en.folder_settings_title });
    expect(editor).toHaveTextContent(paperless.path);
    expect(editor).toHaveTextContent(en.exclusions_none);
    expect(editor).toHaveTextContent("**/tmp/**");
    expect(editor).toHaveTextContent("*.draft.pdf");

    const input = within(editor).getByLabelText(en.exclusions_input_label);
    await fireEvent.input(input, { target: { value: "*.draft.pdf" } });
    await fireEvent.click(within(editor).getByRole("button", { name: en.exclusions_add }));
    await waitFor(() => expect(screen.getAllByTestId("exclusion-pattern")).toHaveLength(1));
    expect(screen.getByTestId("folder-exclusions")).toHaveTextContent("Exclusions (1)");
    await waitFor(() => expect(input).toHaveValue(""));

    await fireEvent.input(input, { target: { value: "../outside" } });
    await fireEvent.submit(input.closest("form")!);
    expect(await screen.findByTestId("exclusions-problem")).toHaveTextContent(
      "“../outside” must be relative to the watched folder",
    );

    await fireEvent.click(screen.getByRole("button", { name: "Remove pattern *.draft.pdf" }));
    await waitFor(() => expect(screen.queryAllByTestId("exclusion-pattern")).toHaveLength(0));
    expect((await fake.listWatchedFolders())[0].exclusionPatterns).toEqual([]);

    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("edits Exclusion Patterns in German", async () => {
    await locale.set("de");
    setup();
    await screen.findByTestId("watched-folder");
    await fireEvent.click(screen.getByRole("button", { name: `Einstellungen für ${paperless.path}` }));
    expect(screen.getByTestId("folder-settings-dialog")).toHaveTextContent(de.exclusions_title);
    expect(screen.getByRole("button", { name: de.exclusions_add })).toBeDisabled();
  });

  it("marks a folder that cannot be reached as not available", async () => {
    await locale.set("en");
    const usb: WatchedFolder = { ...paperless, id: 2, path: "/media/anna/USB/Scans", available: false };
    setup({ watchedFolders: [paperless, usb] });
    const rows = await screen.findAllByTestId("watched-folder");
    expect(within(rows[0]).queryByTestId("folder-not-available")).not.toBeInTheDocument();
    expect(within(rows[1]).getByTestId("folder-not-available")).toHaveTextContent(en.folders_not_available);
    expect(within(rows[1]).getByTestId("folder-not-available-hint")).toHaveTextContent(en.folders_not_available_hint);
  });

  it("updates the availability when the backend reports it", async () => {
    await locale.set("de");
    const { fake } = setup();
    const row = await screen.findByTestId("watched-folder");
    expect(within(row).queryByTestId("folder-not-available")).not.toBeInTheDocument();
    fake.setFolderAvailable(paperless.id, false);
    expect(await within(row).findByTestId("folder-not-available")).toHaveTextContent(de.folders_not_available);
    expect(within(row).getByTestId("folder-not-available-hint")).toHaveTextContent(de.folders_not_available_hint);
    fake.setFolderAvailable(paperless.id, true);
    await waitFor(() => expect(within(row).queryByTestId("folder-not-available")).not.toBeInTheDocument());
  });
});
