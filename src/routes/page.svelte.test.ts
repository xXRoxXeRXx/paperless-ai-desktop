import { fireEvent, render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { desktopAdapter } from "#lib/tauri/desktop-adapter.ts";
import type { FakeDesktopAdapter } from "#lib/tauri/fake-desktop-adapter.ts";
import Page from "./+page.svelte";

/** In jsdom the app runs on the fake backend. */
const fake = desktopAdapter as FakeDesktopAdapter;

describe("app shell", () => {
  it("renders the root element with English copy", async () => {
    fake.state.preferences.language = "en";
    await locale.set("en");
    render(Page);
    expect(await screen.findByText(en.home_tagline)).toBeInTheDocument();
    expect(screen.getByTestId("app-root")).toBeInTheDocument();
  });

  it("renders German copy when the stored language is German", async () => {
    fake.state.preferences.language = "de";
    await locale.set("en");
    render(Page);
    expect(await screen.findByText(de.home_tagline)).toBeInTheDocument();
    expect(document.documentElement.lang).toBe("de");
  });

  it("applies the stored theme and accent at start", async () => {
    fake.state.preferences = { language: "en", theme: "dark", accent: "blue", uploadParallelism: 3, startWithSystem: true, checkForUpdates: true };
    render(Page);
    await screen.findByText(en.home_tagline);
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(document.documentElement.dataset.accent).toBe("blue");
    fake.state.preferences = { language: "en", theme: "light", accent: "iris", uploadParallelism: 3, startWithSystem: true, checkForUpdates: true };
  });

  it("signs out from Settings and lands on the connect screen", async () => {
    fake.state.preferences = { language: "en", theme: "light", accent: "iris", uploadParallelism: 3, startWithSystem: true, checkForUpdates: true };
    const account = { kind: "paperlessAi" as const, instanceUrl: "https://paperless.example", userId: "1", displayName: "Anna" };
    fake.state.account = account;
    fake.state.binding = { instanceUrl: account.instanceUrl, userId: account.userId };
    render(Page);
    await fireEvent.click(await screen.findByRole("button", { name: en.nav_settings }));
    expect(await screen.findByTestId("settings-account-user")).toHaveTextContent("Anna");
    await fireEvent.click(screen.getByTestId("settings-sign-out"));
    expect(await screen.findByText(en.home_tagline, {}, { timeout: 3000 })).toBeInTheDocument();
    expect(fake.state.account).toBeNull();
    expect(screen.queryByTestId("settings")).not.toBeInTheDocument();
  });
});
