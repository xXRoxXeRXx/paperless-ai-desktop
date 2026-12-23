import { fireEvent, render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it, vi } from "vitest";

// The demo without Accounts: the fake is made when the adapter is imported.
vi.hoisted(() => window.history.replaceState(null, "", "/?accounts=none"));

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

  it("says that the Account's database cannot be opened, in both languages, and lets the user sign out", async () => {
    await fake.signInWithApiKey({ url: "https://broken.example", apiKey: "pai_demo_anna" });
    for (const [language, copy] of [["de", de], ["en", en]] as const) {
      await storePreferences({ language });
      const { unmount } = render(Page);
      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent(copy.account_unavailable_title);
      expect(screen.getByRole("heading", { name: "Anna" })).toBeInTheDocument();
      if (language === "de") unmount();
    }
    await fireEvent.click(screen.getByRole("button", { name: en.main_sign_out }));
    expect(await screen.findByText(en.home_tagline, {}, { timeout: 3000 })).toBeInTheDocument();
  });

  it("shows the state of the Account signed in now, not of the previous one", async () => {
    fake.state.latencyMs = 0;
    await storePreferences({ language: "en" });
    // Bob's Account was paused earlier; signing in to it announces no change.
    const bob = await fake.signInWithApiKey({ url: "https://paperless.example", apiKey: "pai_demo_bob" });
    if (bob.kind !== "signedIn") throw new Error("not signed in");
    await fake.forAccount(bob.account.id).pauseSync();
    await fake.signOut(bob.account.id);

    await fake.signInWithApiKey({ url: "https://paperless.example", apiKey: "pai_demo_anna" });
    render(Page);
    await vi.waitFor(() => expect(screen.getByTestId("sync-status-title")).toHaveTextContent(en.status_synchronized));
    await fireEvent.click(screen.getByRole("button", { name: en.nav_settings }));
    await fireEvent.click(await screen.findByTestId("settings-sign-out"));
    await screen.findByText(en.home_tagline, {}, { timeout: 3000 });

    await fireEvent.input(screen.getByLabelText(en.connect_url_label), { target: { value: "paperless.example" } });
    await fireEvent.click(screen.getByRole("button", { name: en.connect_check }));
    await fireEvent.click(await screen.findByRole("button", { name: en.signin_use_api_key }));
    await fireEvent.input(screen.getByLabelText(en.signin_api_key), { target: { value: "pai_demo_bob" } });
    await fireEvent.click(screen.getByRole("button", { name: en.signin_submit }));
    await vi.waitFor(() => expect(screen.getByTestId("sync-status-title")).toHaveTextContent(en.status_paused));
    await fake.resumeSync();
    await fake.signOut();
  });

  it("asks for everything under the id of the Account it shows", async () => {
    fake.state.latencyMs = 0;
    await storePreferences({ language: "en" });
    const outcome = await fake.signInWithApiKey({ url: "https://other.example", apiKey: "pai_demo_anna" });
    if (outcome.kind !== "signedIn") throw new Error("not signed in");
    const forAccount = vi.spyOn(fake, "forAccount");
    render(Page);
    await screen.findByTestId("sync-status-title");
    expect(forAccount.mock.calls).toEqual([[outcome.account.id]]);
    forAccount.mockRestore();
    await fake.signOut();
  });

  it("signs in again on the connect screen while another Account is signed in, or goes back to that one", async () => {
    fake.state.latencyMs = 0;
    await storePreferences({ language: "en" });
    await fake.signInWithApiKey({ url: "https://paperless.example", apiKey: "pai_demo_bob" });
    await fake.signInWithApiKey({ url: "https://paperless.example", apiKey: "pai_demo_anna" });
    render(Page);
    await screen.findByTestId("sync-status-title");
    fake.setSyncStatus("signInRequired");
    const again = await screen.findByRole("button", { name: en.status_sign_in_again });
    fake.failNext("signOut");
    await fireEvent.click(again);
    expect(await screen.findByTestId("sign-out-failed")).toHaveTextContent(en.sign_out_failed);
    expect(screen.getByTestId("account-name")).toHaveTextContent("Anna");

    await fireEvent.click(again);
    await screen.findByText(en.home_tagline);
    await fireEvent.click(screen.getByTestId("connect-cancel"));
    await vi.waitFor(() => expect(screen.getByTestId("account-name")).toHaveTextContent("bob"));
    await fake.signOut();
  });

  it("starts afresh for the next Account that is still signed in after signing out", async () => {
    fake.state.latencyMs = 0;
    await storePreferences({ language: "en" });
    // Bob is signed in too, and his Synchronization is paused.
    await fake.signInWithApiKey({ url: "https://paperless.example", apiKey: "pai_demo_bob" });
    await fake.pauseSync();
    await fake.signInWithApiKey({ url: "https://paperless.example", apiKey: "pai_demo_anna" });
    render(Page);
    await vi.waitFor(() => expect(screen.getByTestId("sync-status-title")).toHaveTextContent(en.status_synchronized));

    await fireEvent.click(screen.getByRole("button", { name: en.nav_settings }));
    await fireEvent.click(await screen.findByTestId("settings-sign-out"));
    await vi.waitFor(() => expect(screen.getByTestId("sync-status-title")).toHaveTextContent(en.status_paused));
    await fake.signOut();
  });
});
