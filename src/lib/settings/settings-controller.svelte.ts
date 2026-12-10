import { getLocaleFromNavigator, locale } from "svelte-i18n";
import { resolveLocale } from "../i18n/index";
import type { InstanceKind, LanguageSetting, Preferences, PreferencesPort } from "../tauri/desktop-adapter";
import { applyAppearance, DARK_SCHEME_QUERY, DEFAULT_PREFERENCES } from "./preferences";

/** The UI language a setting stands for; `system` is the language the webview reports. */
export function uiLocaleFor(language: LanguageSetting, systemTag: string | null | undefined): "de" | "en" {
  return language === "system" ? resolveLocale(systemTag) : language;
}

/** The desktop adapter ports SettingsController uses. */
export type SettingsControllerPorts = PreferencesPort;

/**
 * The settings for language, theme, accent and upload parallelism. Every change applies at once
 * (svelte-i18n locale, `data-theme` / `data-accent` on <html>) and is then stored; when storing
 * fails, the previous value comes back. While the theme is `system`, it follows the OS.
 */
export class SettingsController {
  preferences = $state<Preferences>({ ...DEFAULT_PREFERENCES });
  loaded = $state(false);
  saving = $state(false);
  saveFailed = $state(false);
  /** Signing out of Paperless-ngx waits for this question: its API Token stays valid there. */
  confirmingSignOut = $state(false);

  readonly #adapter: SettingsControllerPorts;
  readonly #root: HTMLElement | null;
  readonly #media: MediaQueryList | null;
  #pending: Promise<void> = Promise.resolve();
  /** Counts changes, so a failed save undoes only the latest one. */
  #revision = 0;

  constructor(
    adapter: SettingsControllerPorts,
    root: HTMLElement | null = globalThis.document?.documentElement ?? null,
  ) {
    this.#adapter = adapter;
    this.#root = root;
    this.#media = typeof globalThis.matchMedia === "function" ? globalThis.matchMedia(DARK_SCHEME_QUERY) : null;
  }

  /**
   * Sign out was pressed. A Paperless-ngx Account asks first, since the app cannot revoke its
   * API Token; a Paperless-AI Account signs out at once.
   */
  requestSignOut(kind: InstanceKind, signOut: () => void): void {
    if (kind === "paperlessNgx") this.confirmingSignOut = true;
    else signOut();
  }

  /** The user confirmed signing out of Paperless-ngx. */
  confirmSignOut(signOut: () => void): void {
    if (!this.confirmingSignOut) return;
    this.confirmingSignOut = false;
    signOut();
  }

  cancelSignOut(): void {
    this.confirmingSignOut = false;
  }

  /** Reads the stored preferences and applies them. */
  async load(): Promise<void> {
    try {
      this.preferences = await this.#adapter.getPreferences();
    } catch {
      // Defaults stay in place; the settings page can still store new values.
    }
    this.loaded = true;
    this.apply();
  }

  /** Follows OS theme changes while the theme is `system`. Returns a stop function. */
  watchSystemTheme(): () => void {
    const media = this.#media;
    if (!media) return () => {};
    const listener = () => {
      if (this.preferences.theme === "system") this.apply();
    };
    media.addEventListener("change", listener);
    return () => media.removeEventListener("change", listener);
  }

  /** Changes one or more settings: applies them at once, then stores them. */
  update(patch: Partial<Preferences>): Promise<void> {
    const previous = { ...this.preferences };
    const next = { ...previous, ...patch };
    this.preferences = next;
    const revision = ++this.#revision;
    this.apply();
    // Saves run one after another, so the last change is the one stored.
    this.#pending = this.#pending.then(() => this.#save(next, previous, revision));
    return this.#pending;
  }

  async #save(next: Preferences, previous: Preferences, revision: number): Promise<void> {
    this.saving = true;
    this.saveFailed = false;
    try {
      await this.#adapter.setPreferences(next);
    } catch {
      this.saveFailed = true;
      // Only undo when nothing newer was chosen meanwhile.
      if (this.#revision === revision) {
        this.preferences = previous;
        this.apply();
      }
    } finally {
      this.saving = false;
    }
  }

  apply(): void {
    const { language, theme, accent } = this.preferences;
    void locale.set(uiLocaleFor(language, getLocaleFromNavigator()));
    if (this.#root) applyAppearance(this.#root, theme, accent, this.#media?.matches ?? false);
  }
}
