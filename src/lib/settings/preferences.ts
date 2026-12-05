import type { Preferences, ThemeSetting } from "../tauri/desktop-adapter";

/** What the app uses until the stored preferences are read (the backend's defaults too). */
export const DEFAULT_PREFERENCES: Preferences = {
  language: "system",
  theme: "system",
  startWithSystem: true,
  checkForUpdates: true,
};

export const LANGUAGE_OPTIONS = ["system", "de", "en"] as const;
export const THEME_OPTIONS = ["system", "light", "dark"] as const;

/** The media query for "the system uses a dark theme". */
export const DARK_SCHEME_QUERY = "(prefers-color-scheme: dark)";

/** The theme actually shown: `system` follows the OS. */
export function effectiveTheme(theme: ThemeSetting, systemPrefersDark: boolean): "light" | "dark" {
  if (theme === "system") return systemPrefersDark ? "dark" : "light";
  return theme;
}

/** Applies the theme as the design tokens expect it on <html>: `data-theme="dark"` (absent = light). */
export function applyAppearance(root: HTMLElement, theme: ThemeSetting, systemPrefersDark: boolean): void {
  if (effectiveTheme(theme, systemPrefersDark) === "dark") root.dataset.theme = "dark";
  else delete root.dataset.theme;
}
