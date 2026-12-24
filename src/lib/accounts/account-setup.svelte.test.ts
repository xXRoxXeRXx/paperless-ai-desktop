import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { DEMO_ACCOUNTS } from "../tauri/demo-accounts";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { AccountSession } from "./account-session.svelte";
import { AccountSetup } from "./account-setup.svelte";
import AccountSetupScreen from "./AccountSetupScreen.svelte";

/** A user who has just added an Account to those of `fake`. */
async function added(
  fake = new FakeDesktopAdapter({ accounts: DEMO_ACCOUNTS }),
  signIn = { url: "https://new.example", apiKey: "pai_demo_anna" },
) {
  const others = (await fake.listAccounts()).map((entry) => new AccountSession(fake, entry));
  const outcome = await fake.signInWithApiKey(signIn);
  if (outcome.kind !== "signedIn") throw new Error("not signed in");
  const session = new AccountSession(fake, { account: outcome.account, state: "signedIn", signedIn: true });
  const onDone = vi.fn();
  const setup = new AccountSetup(fake, session, others, onDone);
  return { fake, session, setup, onDone, folders: () => fake.forAccount(session.id).listWatchedFolders() };
}

describe("AccountSetup", () => {
  it("starts with the display name and stores what the user enters", async () => {
    const { fake, session, setup } = await added();
    expect(setup.name).toBe("Anna");
    setup.name = " Home ";
    await setup.saveName();
    expect(session.account.name).toBe("Home");
    expect((await fake.listAccounts()).at(-1)?.account.name).toBe("Home");
    expect(setup.step).toBe("folders");
  });

  it("falls back to the display name when the name is empty", async () => {
    const { session, setup } = await added();
    setup.name = " ";
    await setup.saveName();
    expect(session.account.name).toBe("Anna");
  });

  it("is done after the name when no other Account has Watched Folders", async () => {
    const { setup, onDone } = await added(new FakeDesktopAdapter());
    await setup.saveName();
    expect(onDone).toHaveBeenCalledOnce();
    expect(setup.step).toBe("name");
  });

  it("offers every Account with Watched Folders, also a signed-out one, and selects none", async () => {
    const { setup, onDone, folders } = await added();
    await setup.saveName();
    expect(setup.sources.map(({ account }) => account.name)).toContain("Archive");
    expect(setup.sources.every((source) => source.folders.length > 0)).toBe(true);
    expect(setup.sourceId).toBeNull();
    await setup.copyFolders();
    expect(onDone).not.toHaveBeenCalled();
    setup.skip();
    expect(onDone).toHaveBeenCalledOnce();
    expect(await folders()).toEqual([]);
  });

  it("does not offer an Account whose folders cannot be read", async () => {
    const fake = new FakeDesktopAdapter({ accounts: DEMO_ACCOUNTS });
    fake.failAlways("listWatchedFolders");
    const { setup, onDone } = await added(fake);
    await setup.saveName();
    expect(onDone).toHaveBeenCalledOnce();
  });

  it("stays on a step that failed, so it can be tried again", async () => {
    const { fake, setup, onDone, folders } = await added();
    fake.failNext("renameAccount");
    await setup.saveName();
    expect([setup.failed, setup.step]).toEqual([true, "name"]);
    await setup.saveName();
    expect([setup.failed, setup.step]).toEqual([false, "folders"]);

    setup.sourceId = 1;
    fake.failNext("copyWatchedFoldersFrom");
    await setup.copyFolders();
    expect(setup.failed).toBe(true);
    expect(onDone).not.toHaveBeenCalled();
    await setup.copyFolders();
    expect(onDone).toHaveBeenCalledOnce();
    const copied = (await folders()).map((folder) => folder.path);
    expect(copied).toEqual((await fake.forAccount(1).listWatchedFolders()).map((folder) => folder.path));
  });
});

/** Adds bob on the Instance of Account 1. */
const sameInstance = () => added(undefined, { url: "https://paperless.example.com", apiKey: "pai_demo_bob" });

describe("copying from an Account of the same Instance", () => {
  it("asks first, and copies nothing when the user cancels", async () => {
    const { fake, setup, onDone, folders } = await sameInstance();
    await setup.saveName();
    setup.sourceId = 1;
    await setup.copyFolders();
    expect(setup.shared.map(({ accountName }) => accountName)).toEqual(["Private", "Private"]);
    setup.cancelShared();
    expect([setup.shared, setup.step]).toEqual([[], "folders"]);
    expect(onDone).not.toHaveBeenCalled();
    expect(await folders()).toEqual([]);

    await setup.copyFolders();
    fake.failNext("copyWatchedFoldersFrom");
    await setup.confirmShared();
    expect([setup.shared, setup.failed]).toEqual([[], true]);

    await setup.copyFolders();
    await setup.confirmShared();
    expect(onDone).toHaveBeenCalledOnce();
    expect(await folders()).toHaveLength(2);
  });

  it("does not ask for the folders of an Account elsewhere", async () => {
    const { setup, onDone } = await sameInstance();
    await setup.saveName();
    setup.sourceId = 2;
    await setup.copyFolders();
    expect(setup.shared).toEqual([]);
    expect(onDone).toHaveBeenCalledOnce();
  });

  it("shows the question", async () => {
    await locale.set("en");
    const { setup, onDone } = await sameInstance();
    render(AccountSetupScreen, { setup });
    await setup.saveName();
    setup.sourceId = 1;
    await fireEvent.click(await screen.findByRole("button", { name: en.setup_folders_copy }));
    expect(await screen.findByTestId("shared-folders-dialog")).toHaveTextContent(en.shared_folders_effect_ai);
    expect(screen.getByRole("button", { name: en.shared_folders_cancel })).toHaveFocus();
    await fireEvent.click(screen.getByRole("button", { name: en.shared_folders_copy }));
    await waitFor(() => expect(onDone).toHaveBeenCalledOnce());
  });
});

describe("AccountSetupScreen", () => {
  it("leads through both steps in both languages", async () => {
    for (const [language, copy] of [["de", de], ["en", en]] as const) {
      await locale.set(language);
      const { setup, onDone, folders } = await added();
      const { unmount } = render(AccountSetupScreen, { setup });
      const name = screen.getByLabelText(copy.setup_name_label);
      expect(name).toHaveValue("Anna");
      expect(name).toHaveFocus();
      await fireEvent.input(name, { target: { value: "Home" } });
      await fireEvent.click(screen.getByRole("button", { name: copy.setup_continue }));

      expect(await screen.findByRole("heading", { name: copy.setup_folders_title })).toHaveFocus();
      const choices = screen.getAllByRole("radio");
      expect(choices.length).toBeGreaterThan(1);
      for (const choice of choices) expect(choice).not.toBeChecked();
      const copyButton = screen.getByRole("button", { name: copy.setup_folders_copy });
      expect(copyButton).toBeDisabled();
      await waitFor(() => expect(screen.getByRole("button", { name: copy.setup_skip })).toBeEnabled());

      await fireEvent.click(choices[0]);
      expect(copyButton).toBeEnabled();
      await fireEvent.click(copyButton);
      await waitFor(() => expect(onDone).toHaveBeenCalledOnce());
      expect(await folders()).not.toEqual([]);
      unmount();
    }
  });

  it("says when a step failed", async () => {
    await locale.set("en");
    const { fake, setup } = await added();
    render(AccountSetupScreen, { setup });
    fake.failNext("renameAccount");
    await fireEvent.click(screen.getByRole("button", { name: en.setup_continue }));
    expect(await screen.findByRole("alert")).toHaveTextContent(en.setup_name_failed);

    // A name that can never be saved keeps nobody here.
    fake.failAlways("renameAccount");
    await fireEvent.click(screen.getByRole("button", { name: en.setup_skip }));
    expect(await screen.findByRole("heading", { name: en.setup_folders_title })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });
});
