import { addMessages, getLocaleFromNavigator, init, locale } from "svelte-i18n";
import de from "./de.json";
import en from "./en.json";

/** The UI languages. English is the source; every key in en.json must exist in de.json. */
export const supportedLocales = ["en", "de"] as const;
export type SupportedLocale = (typeof supportedLocales)[number];
export const fallbackLocale: SupportedLocale = "en";

export function isSupportedLocale(value: string | null | undefined): value is SupportedLocale {
  return typeof value === "string" && (supportedLocales as readonly string[]).includes(value);
}

/** Maps a browser or system language tag such as "de-AT" to a UI language, English if none fits. */
export function resolveLocale(languageTag: string | null | undefined): SupportedLocale {
  const language = languageTag?.split(/[-_]/)[0]?.toLowerCase();
  return isSupportedLocale(language) ? language : fallbackLocale;
}

addMessages("en", en);
addMessages("de", de);

init({
  fallbackLocale,
  initialLocale: resolveLocale(getLocaleFromNavigator()),
});

if (typeof document !== "undefined") {
  locale.subscribe((current) => {
    document.documentElement.lang = resolveLocale(current);
  });
}
