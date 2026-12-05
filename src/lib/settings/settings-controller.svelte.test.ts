import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { get } from "svelte/store";
import { locale } from "svelte-i18n";
import { afterEach, describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { UpdateController } from "../update/update-controller.svelte";
import { AboutController } from "./about-controller.svelte";
import { applyAppearance, DEFAULT_PREFERENCES, effectiveTheme } from "./preferences";
import SettingsScreen from "./SettingsScreen.svelte";
import { SettingsController, uiLocaleFor } from "./settings-controller.svelte";

/** A fake `matchMedia` for the dark scheme query whose answer tests can flip. */
function fakeDarkScheme(matches: boolean) {
  const listeners = new Set<() => void>();
  const media = {
    matches,
    addEventListener: (_: string, listener: () => void) => listeners.add(listener),
    removeEventListener: (_: string, listener: () => void) => listeners.delete(listener),
  };
  vi.stubGlobal("matchMedia", () => media);
  return {
    set(dark: boolean) {
      media.matches = dark;
      for (const listener of listeners) listener();
    },
    listeners,
  };
}

const root = () => document.createElement("html");

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("appearance helpers", () => {
  it("follows the system theme only for `system`", () => {
    expect(effectiveTheme("system", true)).toBe("dark");
    expect(effectiveTheme("system", false)).toBe("light");
    expect(effectiveTheme("light", true)).toBe("light");
    expect(effectiveTheme("dark", false)).toBe("dark");
  });

  it("sets data-theme only for dark", () => {
    const element = root();
    applyAppearance(element, "dark", false);
    expect(element.dataset.theme).toBe("dark");
    applyAppearance(element, "light", true);
    expect(element.hasAttribute("data-theme")).toBe(false);
  });

  it("maps the language setting to a UI language", () => {
    expect(uiLocaleFor("system", "de-AT")).toBe("de");
    expect(uiLocaleFor("system", "fr-FR")).toBe("en");
    expect(uiLocaleFor("en", "de-DE")).toBe("en");
    expect(uiLocaleFor("de", "en-US")).toBe("de");
  });
});

describe("SettingsController", () => {
  it("loads the stored preferences and applies them", async () => {
    fakeDarkScheme(false);
    const element = root();
    const fake = new FakeDesktopAdapter({
      preferences: { language: "de", theme: "dark", startWithSystem: true, checkForUpdates: true },
    });
    const controller = new SettingsController(fake, element);
    await controller.load();
    expect(controller.loaded).toBe(true);
    expect(controller.preferences.theme).toBe("dark");
    expect(element.dataset.theme).toBe("dark");
    expect(get(locale)).toBe("de");
  });

  it("applies a change at once and stores it", async () => {
    fakeDarkScheme(false);
    const element = root();
    const fake = new FakeDesktopAdapter();
    const controller = new SettingsController(fake, element);
    await controller.load();

    const saving = controller.update({ theme: "dark" });
    // Applied before the backend answered.
    expect(element.dataset.theme).toBe("dark");
    await saving;
    expect(fake.state.preferences).toEqual({ ...DEFAULT_PREFERENCES, theme: "dark" });

    await controller.update({ language: "en" });
    expect(get(locale)).toBe("en");
    await controller.update({ language: "de" });
    expect(get(locale)).toBe("de");
    expect(fake.state.preferences.language).toBe("de");
  });

  it("follows the system theme while the theme is `system`", async () => {
    const scheme = fakeDarkScheme(false);
    const element = root();
    const controller = new SettingsController(new FakeDesktopAdapter(), element);
    await controller.load();
    const stop = controller.watchSystemTheme();
    expect(element.hasAttribute("data-theme")).toBe(false);

    scheme.set(true);
    expect(element.dataset.theme).toBe("dark");

    await controller.update({ theme: "light" });
    scheme.set(true);
    expect(element.hasAttribute("data-theme")).toBe(false);

    stop();
    expect(scheme.listeners.size).toBe(0);
  });

  it("puts the previous value back when storing fails", async () => {
    fakeDarkScheme(false);
    const element = root();
    const fake = new FakeDesktopAdapter();
    fake.setPreferences = () => Promise.reject(new Error("disk full"));
    const controller = new SettingsController(fake, element);
    await controller.load();

    await controller.update({ theme: "dark" });

    expect(controller.saveFailed).toBe(true);
    expect(controller.preferences.theme).toBe("system");
    expect(element.hasAttribute("data-theme")).toBe(false);
    expect(controller.saving).toBe(false);
  });

  it("stores the last of several quick changes", async () => {
    fakeDarkScheme(false);
    const fake = new FakeDesktopAdapter({ latencyMs: 5 });
    const setPreferences = vi.spyOn(fake, "setPreferences");
    const controller = new SettingsController(fake, root());
    await controller.load();
    void controller.update({ theme: "light" });
    void controller.update({ theme: "system" });
    await controller.update({ theme: "dark" });
    expect(setPreferences).toHaveBeenCalledTimes(3);
    expect(fake.state.preferences.theme).toBe("dark");
  });

  it("keeps the defaults when the preferences cannot be read", async () => {
    fakeDarkScheme(true);
    const element = root();
    const fake = new FakeDesktopAdapter();
    fake.getPreferences = () => Promise.reject(new Error("locked"));
    const controller = new SettingsController(fake, element);
    await controller.load();
    expect(controller.preferences).toEqual(DEFAULT_PREFERENCES);
    expect(element.dataset.theme).toBe("dark");
  });

});

describe("SettingsScreen", () => {
  async function renderWith(fake: FakeDesktopAdapter) {
    fakeDarkScheme(false);
    const element = root();
    const controller = new SettingsController(fake, element);
    await controller.load();
    const onBack = vi.fn();
    const about = new AboutController(fake, async () => ({ rust: [], npm: [] }));
    const account = { instanceUrl: "https://paperless.example", userId: "1", displayName: "Anna" };
    const updates = new UpdateController(fake);
    render(SettingsScreen, { controller, about, updates, account, onBack });
    return { element, onBack, controller };
  }

  it("shows every option in English with the stored values checked", async () => {
    const { onBack } = await renderWith(new FakeDesktopAdapter({ preferences: { ...DEFAULT_PREFERENCES, language: "en" } }));
    expect(screen.getByRole("heading", { name: en.settings_title })).toBeInTheDocument();

    const language = within(screen.getByRole("group", { name: en.settings_language }));
    expect(language.getAllByRole("radio").map((radio) => radio.closest("label")?.textContent?.trim())).toEqual([
      en.settings_language_system,
      en.settings_language_de,
      en.settings_language_en,
    ]);
    expect(language.getByRole("radio", { name: en.settings_language_en })).toBeChecked();

    const theme = within(screen.getByRole("group", { name: en.settings_theme }));
    expect(theme.getAllByRole("radio")).toHaveLength(3);
    expect(theme.getByRole("radio", { name: en.settings_theme_system })).toBeChecked();

    // No accent colour and no upload parallelism to choose.
    expect(screen.queryByTestId("settings-accent")).not.toBeInTheDocument();
    expect(screen.queryByTestId("settings-parallelism")).not.toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: en.settings_back }));
    expect(onBack).toHaveBeenCalledOnce();
  });

  it("changes and stores each setting, switching the UI to German at once", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ preferences: { ...DEFAULT_PREFERENCES, language: "en" } });
    const { element, controller } = await renderWith(fake);

    await fireEvent.click(screen.getByRole("radio", { name: en.settings_theme_dark }));
    await fireEvent.click(screen.getByRole("radio", { name: en.settings_language_de }));
    await controller.update({});

    expect(element.dataset.theme).toBe("dark");
    expect(fake.state.preferences).toEqual({ language: "de", theme: "dark", startWithSystem: true, checkForUpdates: true });
    expect(await screen.findByRole("heading", { name: de.settings_title })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: de.settings_theme_dark })).toBeChecked();
  });

  it("says when a setting could not be saved", async () => {
    const fake = new FakeDesktopAdapter({ preferences: { ...DEFAULT_PREFERENCES, language: "de" } });
    fake.setPreferences = () => Promise.reject(new Error("disk full"));
    const { controller } = await renderWith(fake);
    await fireEvent.click(screen.getByRole("radio", { name: de.settings_theme_dark }));
    await controller.update({});
    expect(await screen.findByTestId("settings-save-failed")).toHaveTextContent(de.settings_save_failed);
    const theme = within(screen.getByRole("group", { name: de.settings_theme }));
    expect(theme.getByRole("radio", { name: de.settings_theme_system })).toBeChecked();
  });

  it("turns starting with the system off and on, on by default", async () => {
    const fake = new FakeDesktopAdapter({ preferences: { ...DEFAULT_PREFERENCES, language: "en" } });
    const { controller } = await renderWith(fake);
    const toggle = screen.getByRole("switch", { name: en.settings_start_with_system });
    expect(toggle).toBeChecked();
    expect(toggle).toHaveAccessibleDescription(en.settings_start_with_system_hint);

    await fireEvent.click(toggle);
    await controller.update({});
    expect(fake.state.preferences.startWithSystem).toBe(false);
    expect(toggle).not.toBeChecked();

    await fireEvent.click(toggle);
    await controller.update({});
    expect(fake.state.preferences.startWithSystem).toBe(true);
  });

  it("switches back when the system refuses the change, in German", async () => {
    const fake = new FakeDesktopAdapter({ preferences: { ...DEFAULT_PREFERENCES, language: "de" }, loginItemRefused: true });
    const { controller } = await renderWith(fake);
    const toggle = screen.getByRole("switch", { name: de.settings_start_with_system });
    await fireEvent.click(toggle);
    await waitFor(() => expect(controller.saving).toBe(false));
    expect(await screen.findByTestId("settings-save-failed")).toHaveTextContent(de.settings_save_failed);
    expect(toggle).toBeChecked();
    expect(fake.state.preferences.startWithSystem).toBe(true);
  });
});
