import { describe, expect, it } from "vitest";
import { get } from "svelte/store";
import { locale, t } from "svelte-i18n";
import { formatOccurredAt } from "../activity/activity-controller.svelte";
import { formatRate } from "../sync/sync-status-controller.svelte";
import en from "./en.json";
import languageTags from "./language-tags.json";
import { localeNames, messages, resolveLocale, supportedLocales, type SupportedLocale } from "./index";

type Key = keyof typeof en;
const keys = Object.keys(en) as Key[];

/** The plural categories a whole number needs. Romance languages use `other` for "many" (millions). */
const PLURALS: Record<SupportedLocale, string[]> = {
  de: ["one", "other"],
  en: ["one", "other"],
  es: ["one", "other"],
  fr: ["one", "other"],
  it: ["one", "other"],
  nl: ["one", "other"],
  pl: ["few", "many", "one", "other"],
  "pt-BR": ["one", "other"],
  "zh-Hans": ["other"],
  ja: ["other"],
};

/** `{name}`, `{name, number}` and `{name, plural` of a message, sorted. */
const placeholders = (text: string) =>
  [...text.matchAll(/\{\s*(\w+)\s*(,\s*(?:number|plural)\s*)?(?=[,}])/g)].map((match) => match[0].replace(/\s/g, "")).sort();

/** The names the frontend passes, so a message that uses another one shows up as missing. */
const valuesOf = (text: string) =>
  Object.fromEntries(
    [...text.matchAll(/\{\s*(\w+)\s*(,)?/g)].map(([, name, typed]) => [name, typed ? 3 : `<${name}>`]),
  );

describe("locale files", () => {
  it("are all registered", () => {
    const files = Object.keys(import.meta.glob("./*.json")).filter((file) => file !== "./language-tags.json");
    expect(files.sort()).toEqual(supportedLocales.map((language) => `./${language}.json`).sort());
    expect(Object.keys(localeNames)).toEqual(supportedLocales);
  });

  describe.each(supportedLocales)("%s", (language) => {
    const texts: Record<string, string> = messages[language];

    it("has exactly the keys of en.json", () => {
      expect(Object.keys(texts).filter((key) => !(key in en)), "not in en.json").toEqual([]);
      expect(keys.filter((key) => !(key in texts)), "missing").toEqual([]);
    });

    it("has no empty strings", () => {
      expect(keys.filter((key) => !texts[key].trim())).toEqual([]);
    });

    it("has the placeholders of en.json", () => {
      for (const key of keys) expect(placeholders(texts[key]), key).toEqual(placeholders(en[key]));
    });

    it("has the plural categories the language needs", () => {
      const plurals = keys.filter((key) => en[key].includes(", plural,"));
      expect(plurals.length).toBeGreaterThan(0);
      for (const key of plurals) {
        const categories = [...texts[key].matchAll(/(=?\w+)\s*\{/g)].map((match) => match[1]);
        expect(categories.sort(), key).toEqual(PLURALS[language]);
      }
    });

    it("keeps the product names", () => {
      for (const key of keys) {
        for (const name of ["Paperless-AI", "Paperless-ngx"]) {
          expect(texts[key].includes(name), `${key}: ${name}`).toBe(en[key].includes(name));
        }
      }
    });

    it("quotes the menu of Paperless-AI, which has only English and German", () => {
      const menu = language === "de" ? "Einstellungen → API-Schlüssel" : "Settings → API keys";
      expect(texts.signin_api_key_hint).toContain(menu);
      expect(texts.signin_error_not_personal_key).toContain(menu);
    });

    it("fills in every value", async () => {
      await locale.set(language);
      for (const key of keys) {
        const text = get(t)(key, { values: valuesOf(en[key]) });
        // An apostrophe before a brace would switch the placeholder off.
        expect(text, key).not.toMatch(/[{}]/);
        for (const value of Object.values(valuesOf(en[key]))) expect(text, key).toContain(String(value));
      }
    });
  });

  it("uses the Polish plural forms", async () => {
    await locale.set("pl");
    const remaining = (count: number) => get(t)("status_remaining", { values: { count } });
    expect([1, 3, 5, 22].map(remaining)).toEqual(["Pozostał 1 plik", "Pozostały 3 pliki", "Pozostało 5 plików", "Pozostały 22 pliki"]);
  });
});

describe("resolveLocale", () => {
  // The backend is tested with the same list (`locale.rs`).
  it.each(Object.entries(languageTags))("maps %o to %s", (tag, language) => {
    expect(resolveLocale(tag)).toBe(language);
  });

  it("keeps every UI language and falls back to English", () => {
    for (const language of supportedLocales) expect(resolveLocale(language)).toBe(language);
    expect(resolveLocale(undefined)).toBe("en");
    expect(resolveLocale(null)).toBe("en");
  });
});

describe("svelte-i18n setup", () => {
  it.each(supportedLocales)("translates into %s", async (language) => {
    await locale.set(language);
    expect(get(t)("home_tagline")).toBe(messages[language].home_tagline);
    expect(document.documentElement.lang).toBe(language);
  });

  it("formats dates and numbers in the chosen language", async () => {
    const count = () => get(t)("status_synchronizing_count", { values: { done: 1234, total: 56789 } });
    await locale.set("en");
    expect(count()).toBe("Synchronizing 1,234 of 56,789");
    await locale.set("de");
    expect(count()).toBe("Synchronisiere 1.234 von 56.789");

    const at = new Date(2026, 2, 5, 14, 30).getTime();
    expect(formatOccurredAt(at, "ja")).toContain("2026/03/05");
    expect(formatOccurredAt(at, "zh-Hans")).toContain("2026年3月5日");
    expect(formatOccurredAt(at, "pl")).toContain("5 mar 2026");
    expect(formatRate(1_200_000, "fr")).toContain("1,2");
  });
});
