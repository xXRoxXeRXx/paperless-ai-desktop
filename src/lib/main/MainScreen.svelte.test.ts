import { fireEvent, render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import MainScreen from "./MainScreen.svelte";

const account = { instanceUrl: "https://paperless.example.com", userId: "2", displayName: "bob" };

describe("MainScreen", () => {
  it("shows the Account's name and Instance URL", async () => {
    await locale.set("en");
    render(MainScreen, { account });
    expect(screen.getByTestId("account-name")).toHaveTextContent("bob");
    expect(screen.getByTestId("account-instance")).toHaveTextContent("https://paperless.example.com");
    expect(screen.getByText(en.main_signed_in_as)).toBeInTheDocument();
  });

  it("signs out from the header", async () => {
    await locale.set("en");
    const onSignOut = vi.fn();
    const { rerender } = render(MainScreen, { account, onSignOut });
    await fireEvent.click(screen.getByRole("button", { name: en.main_sign_out }));
    expect(onSignOut).toHaveBeenCalledOnce();

    await rerender({ account, onSignOut, signingOut: true });
    expect(screen.getByRole("button", { name: en.main_sign_out })).toBeDisabled();
  });

  it("speaks German", async () => {
    await locale.set("de");
    render(MainScreen, { account });
    expect(screen.getByText(de.main_signed_in_as)).toBeInTheDocument();
  });
});
