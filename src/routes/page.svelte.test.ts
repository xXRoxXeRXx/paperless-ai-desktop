import { fireEvent, render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { DEFAULT_PREFERENCES } from "#lib/settings/preferences.ts";
import { desktopAdapter, type Preferences } from "#lib/tauri/desktop-adapter.ts";
import type { FakeDesktopAdapter } from "#lib/tauri/fake-desktop-adapter.ts";
import Page from "./+page.svelte";

/** In jsdom the app runs on the fake backend; the tests set it up through the adapter. */
const fake = desktopAdapter as FakeDesktopAdapter;

/** Stores preferences as the Settings screen would. */
const storePreferences = (changes: Partial<Preferences>) => fake.setPreferences({ ...DEFAULT_PREFERENCES, ...changes });

describe("app shell", () => {
  it("renders the root element with English copy", async () => {
    await storePreferences({ language: "en" });
    await locale.set("en");
    render(Page);
    expect(await screen.findByText(en.home_tagline)).toBeInTheDocument();
    expect(screen.getByTestId("app-root")).toBeInTheDocument();
  });

  it("renders German copy when the stored language is German", async () => {
    await storePreferences({ language: "de" });
    await locale.set("en");
    render(Page);
    expect(await screen.findByText(de.home_tagline)).toBeInTheDocument();
    expect(document.documentElement.lang).toBe("de");
  });

  it("applies the stored theme and accent at start", async () => {
    await storePreferences({ language: "en", theme: "dark", accent: "blue" });
    render(Page);
    await screen.findByText(en.home_tagline);
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(document.documentElement.dataset.accent).toBe("blue");
  });

  it("signs out from Settings and lands on the connect screen", async () => {
    await storePreferences({ language: "en" });
    // Signed in with a demo API Key, as on the connect screen.
    await fake.signInWithApiKey({ url: "https://paperless.example", apiKey: "pai_demo_anna" });
    render(Page);
    await fireEvent.click(await screen.findByRole("button", { name: en.nav_settings }));
    expect(await screen.findByTestId("settings-account-user")).toHaveTextContent("Anna");
    await fireEvent.click(screen.getByTestId("settings-sign-out"));
    expect(await screen.findByText(en.home_tagline, {}, { timeout: 3000 })).toBeInTheDocument();
    expect(await fake.getAccount()).toEqual({ kind: "signedOut" });
    expect(screen.queryByTestId("settings")).not.toBeInTheDocument();
  });
});
