import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { get } from "svelte/store";
import { locale } from "svelte-i18n";
import { afterEach, describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { UpdateController } from "../update/update-controller.svelte";
import { InstanceController } from "../instance/instance-controller.svelte";
import { applyAppearance, DEFAULT_PREFERENCES, effectiveTheme, PARALLELISM_OPTIONS } from "./preferences";
import SettingsView from "./SettingsView.svelte";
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

describe("sign-out confirmation", () => {
  it("signs out of Paperless-AI at once", () => {
    const controller = new SettingsController(new FakeDesktopAdapter(), root());
    const signOut = vi.fn();
    controller.requestSignOut("paperlessAi", signOut);
    expect(signOut).toHaveBeenCalledOnce();
    expect(controller.confirmingSignOut).toBe(false);
  });

  it("asks before signing out of Paperless-ngx, whose API Token stays valid", () => {
    const controller = new SettingsController(new FakeDesktopAdapter(), root());
    const signOut = vi.fn();
    controller.requestSignOut("paperlessNgx", signOut);
    expect(controller.confirmingSignOut).toBe(true);
    expect(signOut).not.toHaveBeenCalled();

    controller.cancelSignOut();
    expect(controller.confirmingSignOut).toBe(false);
    controller.confirmSignOut(signOut);
    expect(signOut).not.toHaveBeenCalled();

    controller.requestSignOut("paperlessNgx", signOut);
    controller.confirmSignOut(signOut);
    expect(signOut).toHaveBeenCalledOnce();
    expect(controller.confirmingSignOut).toBe(false);
  });
});

describe("parallelism options", () => {
  it("offers 1 to 8", () => {
    expect(PARALLELISM_OPTIONS).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
  });
});

describe("appearance helpers", () => {
  it("follows the system theme only for `system`", () => {
    expect(effectiveTheme("system", true)).toBe("dark");
    expect(effectiveTheme("system", false)).toBe("light");
    expect(effectiveTheme("light", true)).toBe("light");
    expect(effectiveTheme("dark", false)).toBe("dark");
  });

  it("sets data-theme only for dark and data-accent only for non-iris", () => {
    const element = root();
    applyAppearance(element, "dark", "green", false);
    expect(element.dataset.theme).toBe("dark");
    expect(element.dataset.accent).toBe("green");
    applyAppearance(element, "light", "iris", true);
    expect(element.hasAttribute("data-theme")).toBe(false);
    expect(element.hasAttribute("data-accent")).toBe(false);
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
      preferences: { language: "de", theme: "dark", accent: "orange", uploadParallelism: 5, startWithSystem: true, checkForUpdates: true },
    });
    const controller = new SettingsController(fake, element);
    await controller.load();
    expect(controller.loaded).toBe(true);
    expect(controller.preferences.uploadParallelism).toBe(5);
    expect(element.dataset.theme).toBe("dark");
    expect(element.dataset.accent).toBe("orange");
    expect(get(locale)).toBe("de");
  });

  it("applies a change at once and stores it", async () => {
    fakeDarkScheme(false);
    const element = root();
    const fake = new FakeDesktopAdapter();
    const controller = new SettingsController(fake, element);
    await controller.load();

    const saving = controller.update({ theme: "dark", accent: "blue" });
    // Applied before the backend answered.
    expect(element.dataset.theme).toBe("dark");
    expect(element.dataset.accent).toBe("blue");
    await saving;
    expect(fake.state.preferences).toEqual({ ...DEFAULT_PREFERENCES, theme: "dark", accent: "blue" });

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

    await controller.update({ accent: "green" });

    expect(controller.saveFailed).toBe(true);
    expect(controller.preferences.accent).toBe("iris");
    expect(element.hasAttribute("data-accent")).toBe(false);
    expect(controller.saving).toBe(false);
  });

  it("stores the last of several quick changes", async () => {
    fakeDarkScheme(false);
    const fake = new FakeDesktopAdapter({ latencyMs: 5 });
    const setPreferences = vi.spyOn(fake, "setPreferences");
    const controller = new SettingsController(fake, root());
    await controller.load();
    void controller.update({ uploadParallelism: 4 });
    void controller.update({ uploadParallelism: 6 });
    await controller.update({ uploadParallelism: 8 });
    expect(setPreferences).toHaveBeenCalledTimes(3);
    expect(fake.state.preferences.uploadParallelism).toBe(8);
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

  it("the fake refuses a parallelism outside 1..8", async () => {
    const fake = new FakeDesktopAdapter();
    await expect(fake.setPreferences({ ...DEFAULT_PREFERENCES, uploadParallelism: 9 })).rejects.toMatch("between 1 and 8");
    await expect(fake.setPreferences({ ...DEFAULT_PREFERENCES, uploadParallelism: 0 })).rejects.toMatch("between 1 and 8");
    expect(fake.state.preferences).toEqual(DEFAULT_PREFERENCES);
  });
});

describe("SettingsView", () => {
  async function renderWith(fake: FakeDesktopAdapter) {
    fakeDarkScheme(false);
    const element = root();
    const controller = new SettingsController(fake, element);
    await controller.load();
    const instance = new InstanceController(fake);
    const account = { kind: "paperlessAi" as const, instanceUrl: "https://paperless.example", userId: "1", displayName: "Anna" };
    const updates = new UpdateController(fake);
    render(SettingsView, { controller, instance, updates, account });
    return { element, controller };
  }

  it("shows every option in English with the stored values checked", async () => {
    await renderWith(new FakeDesktopAdapter({ preferences: { ...DEFAULT_PREFERENCES, language: "en" } }));
    expect(screen.getByRole("heading", { name: en.settings_appearance })).toBeInTheDocument();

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

    const accent = within(screen.getByRole("group", { name: en.settings_accent }));
    expect(accent.getAllByRole("radio")).toHaveLength(4);
    expect(accent.getByRole("radio", { name: en.settings_accent_iris })).toBeChecked();

    const parallelism = within(screen.getByRole("group", { name: en.settings_parallelism }));
    expect(parallelism.getAllByRole("radio").map((radio) => (radio as HTMLInputElement).value)).toEqual(
      ["1", "2", "3", "4", "5", "6", "7", "8"],
    );
    expect(parallelism.getByRole("radio", { name: "3" })).toBeChecked();
  });

  it("changes and stores each setting, switching the UI to German at once", async () => {
    await locale.set("en");
    const fake = new FakeDesktopAdapter({ preferences: { ...DEFAULT_PREFERENCES, language: "en" } });
    const { element, controller } = await renderWith(fake);

    await fireEvent.click(screen.getByRole("radio", { name: en.settings_theme_dark }));
    await fireEvent.click(screen.getByRole("radio", { name: en.settings_accent_green }));
    await fireEvent.click(screen.getByRole("radio", { name: "6" }));
    await fireEvent.click(screen.getByRole("radio", { name: en.settings_language_de }));
    await controller.update({});

    expect(element.dataset.theme).toBe("dark");
    expect(element.dataset.accent).toBe("green");
    expect(fake.state.preferences).toEqual({ language: "de", theme: "dark", accent: "green", uploadParallelism: 6, startWithSystem: true, checkForUpdates: true });
    expect(await screen.findByRole("heading", { name: de.settings_appearance })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: de.settings_theme_dark })).toBeChecked();
  });

  it("says when a setting could not be saved", async () => {
    const fake = new FakeDesktopAdapter({ preferences: { ...DEFAULT_PREFERENCES, language: "de" } });
    fake.setPreferences = () => Promise.reject(new Error("disk full"));
    const { controller } = await renderWith(fake);
    await fireEvent.click(screen.getByRole("radio", { name: de.settings_accent_orange }));
    await controller.update({});
    expect(await screen.findByTestId("settings-save-failed")).toHaveTextContent(de.settings_save_failed);
    expect(screen.getByRole("radio", { name: de.settings_accent_iris })).toBeChecked();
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
