import { supportedLocales } from "../i18n/index";
import type { AccentSetting, LanguageSetting, Preferences, ThemeSetting } from "../tauri/desktop-adapter";

/** What the app uses until the stored preferences are read (the backend's defaults too). */
export const DEFAULT_PREFERENCES: Preferences = {
  language: "system",
  theme: "system",
  accent: "iris",
  uploadParallelism: 3,
  startWithSystem: true,
  checkForUpdates: true,
};

export const LANGUAGE_OPTIONS: readonly LanguageSetting[] = ["system", ...supportedLocales];
export const THEME_OPTIONS = ["system", "light", "dark"] as const;
export const ACCENT_OPTIONS = ["iris", "blue", "green", "orange"] as const;
export const MIN_PARALLELISM = 1;
export const MAX_PARALLELISM = 8;
/** Upload parallelism the settings offer: MIN_PARALLELISM to MAX_PARALLELISM. */
export const PARALLELISM_OPTIONS = Array.from(
  { length: MAX_PARALLELISM - MIN_PARALLELISM + 1 },
  (_, index) => MIN_PARALLELISM + index,
);

/** The media query for "the system uses a dark theme". */
export const DARK_SCHEME_QUERY = "(prefers-color-scheme: dark)";

/** The theme actually shown: `system` follows the OS. */
export function effectiveTheme(theme: ThemeSetting, systemPrefersDark: boolean): "light" | "dark" {
  if (theme === "system") return systemPrefersDark ? "dark" : "light";
  return theme;
}

/**
 * Applies theme and accent as the design tokens expect them on <html>: `data-theme="dark"`
 * (absent = light) and `data-accent` (absent = iris).
 */
export function applyAppearance(
  root: HTMLElement,
  theme: ThemeSetting,
  accent: AccentSetting,
  systemPrefersDark: boolean,
): void {
  if (effectiveTheme(theme, systemPrefersDark) === "dark") root.dataset.theme = "dark";
  else delete root.dataset.theme;
  if (accent === "iris") delete root.dataset.accent;
  else root.dataset.accent = accent;
}
