import { fireEvent, render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { WatchedFoldersController } from "../folders/watched-folders-controller.svelte";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import MainScreen from "./MainScreen.svelte";

const account = { instanceUrl: "https://paperless.example.com", userId: "2", displayName: "bob" };
const folders = () => new WatchedFoldersController(new FakeDesktopAdapter());

describe("MainScreen", () => {
  it("shows the Account's name and Instance URL", async () => {
    await locale.set("en");
    render(MainScreen, { account, folders: folders() });
    expect(screen.getByTestId("account-name")).toHaveTextContent("bob");
    expect(screen.getByTestId("account-instance")).toHaveTextContent("https://paperless.example.com");
    expect(screen.getByText(en.main_signed_in_as)).toBeInTheDocument();
  });

  it("signs out from the header", async () => {
    await locale.set("en");
    const onSignOut = vi.fn();
    const props = { account, folders: folders(), onSignOut };
    const { rerender } = render(MainScreen, props);
    await fireEvent.click(screen.getByRole("button", { name: en.main_sign_out }));
    expect(onSignOut).toHaveBeenCalledOnce();

    await rerender({ ...props, signingOut: true });
    expect(screen.getByRole("button", { name: en.main_sign_out })).toBeDisabled();
  });

  it("shows the Watched Folders section", async () => {
    await locale.set("en");
    render(MainScreen, { account, folders: folders() });
    expect(screen.getByRole("heading", { name: en.folders_title })).toBeInTheDocument();
    expect(await screen.findByTestId("folders-empty")).toBeInTheDocument();
  });

  it("speaks German", async () => {
    await locale.set("de");
    render(MainScreen, { account, folders: folders() });
    expect(screen.getByText(de.main_signed_in_as)).toBeInTheDocument();
  });
});
