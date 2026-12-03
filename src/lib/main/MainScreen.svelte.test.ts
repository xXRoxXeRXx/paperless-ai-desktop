import { render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it } from "vitest";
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

  it("speaks German", async () => {
    await locale.set("de");
    render(MainScreen, { account });
    expect(screen.getByText(de.main_signed_in_as)).toBeInTheDocument();
  });
});
