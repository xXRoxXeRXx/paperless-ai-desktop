import { addMessages, getLocaleFromNavigator, init, locale } from "svelte-i18n";
import de from "./de.json";
import en from "./en.json";
import es from "./es.json";
import fr from "./fr.json";
import it from "./it.json";
import ja from "./ja.json";
import nl from "./nl.json";
import pl from "./pl.json";
import ptBR from "./pt-BR.json";
import zhHans from "./zh-Hans.json";

/** The texts of every UI language. English is the source: the others have exactly its keys. */
export const messages = { de, en, es, fr, it, nl, pl, "pt-BR": ptBR, "zh-Hans": zhHans, ja };
export type SupportedLocale = keyof typeof messages;
/** The UI languages, in the order the settings list them (by their own names). */
export const supportedLocales = Object.keys(messages) as SupportedLocale[];
export const fallbackLocale: SupportedLocale = "en";

/** Each language under its own name, which is the same in every UI language. */
export const localeNames: Record<SupportedLocale, string> = {
  de: "Deutsch",
  en: "English",
  es: "Español",
  fr: "Français",
  it: "Italiano",
  nl: "Nederlands",
  pl: "Polski",
  "pt-BR": "Português (Brasil)",
  "zh-Hans": "简体中文",
  ja: "日本語",
};

/**
 * Maps a browser or system language tag such as "de-AT" to a UI language, English if none fits.
 * The tray menu follows the same rules (Rust `Locale::from_tag`); `language-tags.json` tests both.
 */
export function resolveLocale(languageTag: string | null | undefined): SupportedLocale {
  const [language = "", ...subtags] = (languageTag ?? "").split(/[.@]/)[0].toLowerCase().split(/[-_]/);
  if (language === "pt") return "pt-BR";
  if (language === "zh") {
    // Traditional Chinese has no translation. A script in the tag counts more than the region.
    if (subtags.includes("hans")) return "zh-Hans";
    return subtags.some((subtag) => ["hant", "tw", "hk", "mo"].includes(subtag)) ? fallbackLocale : "zh-Hans";
  }
  return supportedLocales.find((supported) => supported === language) ?? fallbackLocale;
}

for (const supported of supportedLocales) addMessages(supported, messages[supported]);

init({
  fallbackLocale,
  initialLocale: resolveLocale(getLocaleFromNavigator()),
});

if (typeof document !== "undefined") {
  locale.subscribe((current) => {
    document.documentElement.lang = resolveLocale(current);
  });
}
