import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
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
    expect(await screen.findByText(en.connect_intro)).toBeInTheDocument();
    expect(screen.getByTestId("app-root")).toBeInTheDocument();
  });

  it("renders German copy when the stored language is German", async () => {
    await storePreferences({ language: "de" });
    await locale.set("en");
    render(Page);
    expect(await screen.findByText(de.connect_intro)).toBeInTheDocument();
    expect(document.documentElement.lang).toBe("de");
  });

  it("applies the stored theme and accent at start", async () => {
    await storePreferences({ language: "en", theme: "dark", accent: "blue" });
    render(Page);
    await screen.findByText(en.connect_intro);
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(document.documentElement.dataset.accent).toBe("blue");
  });

  it("adds Accounts, switches between them and goes back from the sign-in", async () => {
    fake.state.latencyMs = 0;
    await storePreferences({ language: "en" });
    render(Page);
    const signIn = async (url: string, apiKey: string) => {
      await fireEvent.input(await screen.findByLabelText(en.connect_url_label), { target: { value: url } });
      await fireEvent.click(screen.getByRole("button", { name: en.connect_continue }));
      await fireEvent.click(await screen.findByRole("button", { name: en.signin_more_options }));
      await fireEvent.click(screen.getByRole("button", { name: en.signin_use_api_key }));
      await fireEvent.input(screen.getByLabelText(en.signin_api_key), { target: { value: apiKey } });
      await fireEvent.click(screen.getByRole("button", { name: en.signin_submit }));
    };
    await screen.findByText(en.connect_intro);
    expect(screen.queryByTestId("connect-cancel")).not.toBeInTheDocument();
    await signIn("paperless.example", "pai_demo_anna");
    await fireEvent.click(await screen.findByRole("button", { name: en.setup_continue }));
    expect(await screen.findByTestId("account-name")).toHaveTextContent("Anna");

    await fireEvent.click(screen.getByTestId("account-add"));
    const address = screen.getByLabelText(en.connect_url_label);
    expect(address, "nothing of the last sign-in is left").toHaveValue("");
    await fireEvent.input(address, { target: { value: "typed.example" } });
    await fireEvent.click(screen.getByTestId("connect-cancel"));
    expect(screen.getByTestId("account-name")).toHaveTextContent("Anna");

    await fireEvent.click(screen.getByTestId("account-add"));
    expect(screen.getByLabelText(en.connect_url_label)).toHaveValue("");
    await signIn("paperless.example", "pai_demo_bob");
    const name = await screen.findByLabelText(en.setup_name_label);
    await fireEvent.input(name, { target: { value: "Bob at home" } });
    await fireEvent.click(screen.getByRole("button", { name: en.setup_continue }));
    await waitFor(() => expect(screen.getByTestId("account-name")).toHaveTextContent("Bob at home"));
    expect(screen.getAllByTestId("account-tab")).toHaveLength(2);

    await fireEvent.click(screen.getByTestId("account-add"));
    await signIn("paperless.example", "pai_demo_anna");
    expect(await screen.findByTestId("account-already-added")).toBeInTheDocument();
    expect(screen.getByTestId("account-name")).toHaveTextContent("Anna");
    expect(screen.getAllByTestId("account-tab"), "nothing was added").toHaveLength(2);
  });

  it("starts on the first Account, asks for each under its id, and signs in again after a sign-out", async () => {
    const forAccount = vi.spyOn(fake, "forAccount");
    render(Page);
    expect(await screen.findByTestId("account-name")).toHaveTextContent("Anna");
    expect(forAccount.mock.calls).toEqual([[1], [2]]);
    forAccount.mockRestore();

    await fireEvent.click(screen.getByTestId("account-page-details"));
    await fireEvent.click(screen.getByTestId("account-sign-out"));
    await fireEvent.click(await screen.findByRole("button", { name: en.status_sign_in_again }));
    expect(screen.getByTestId("sign-in-instance")).toHaveTextContent("Paperless-AI · paperless.example");
    expect(screen.queryByLabelText(en.connect_url_label), "the address is fixed").not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: en.connect_change_label })).not.toBeInTheDocument();
    await waitFor(() => expect(screen.getByTestId("sign-in-form")).toBeEnabled());
    await fireEvent.click(screen.getByTestId("connect-cancel"));
    expect(screen.getByTestId("account-name")).toHaveTextContent("Anna");
    expect(screen.getAllByTestId("account-tab"), "the Account stays").toHaveLength(2);

    const signInAgain = async (apiKey: string) => {
      await fireEvent.click(await screen.findByRole("button", { name: en.signin_more_options }));
      await fireEvent.click(await screen.findByRole("button", { name: en.signin_use_api_key }));
      await fireEvent.input(screen.getByLabelText(en.signin_api_key), { target: { value: apiKey } });
      await fireEvent.click(screen.getByRole("button", { name: en.signin_submit }));
    };
    await fireEvent.click(screen.getByRole("button", { name: en.status_sign_in_again }));
    await waitFor(() => expect(screen.getByTestId("sign-in-form")).toBeEnabled());
    await signInAgain("pai_demo_bob");
    const question = await screen.findByRole("alertdialog");
    expect(question).toHaveTextContent("“Bob at home”");
    await fireEvent.click(within(question).getByRole("button", { name: en.other_user_cancel }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    await signInAgain("pai_demo_anna");
    expect(await screen.findByTestId("account-name")).toHaveTextContent("Anna");
    expect(screen.queryByRole("button", { name: en.status_sign_in_again })).toBeNull();
    expect(screen.queryByTestId("account-already-added")).toBeNull();
  });

  it("opens the neighbour of a removed Account, and an empty connect screen after the last one", async () => {
    render(Page);
    for (const name of ["Anna", "Bob at home"]) {
      await waitFor(() => expect(screen.getByTestId("account-name")).toHaveTextContent(name));
      await fireEvent.click(screen.getByTestId("account-page-details"));
      if (name === "Bob at home") {
        // The sign-in just before must not leave its address in the connect screen.
        await fireEvent.click(screen.getByTestId("account-sign-out"));
        await fireEvent.click(await screen.findByRole("button", { name: en.status_sign_in_again }));
        await waitFor(() => expect(screen.getByTestId("sign-in-form")).toBeEnabled());
        await fireEvent.click(screen.getByRole("button", { name: en.signin_more_options }));
        await fireEvent.click(screen.getByRole("button", { name: en.signin_use_api_key }));
        await fireEvent.input(screen.getByLabelText(en.signin_api_key), { target: { value: "pai_demo_bob" } });
        await fireEvent.click(screen.getByRole("button", { name: en.signin_submit }));
        await fireEvent.click(await screen.findByTestId("account-page-details"));
      }
      await fireEvent.click(screen.getByTestId("account-remove"));
      await fireEvent.click(screen.getByTestId("account-remove-confirm"));
    }
    const address = await screen.findByLabelText(en.connect_url_label);
    expect(address).toHaveValue("");
    expect(screen.queryByTestId("connect-cancel")).not.toBeInTheDocument();
  });
});
