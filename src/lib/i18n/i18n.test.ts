import { describe, expect, it } from "vitest";
import { get } from "svelte/store";
import { locale, t } from "svelte-i18n";
import de from "./de.json";
import en from "./en.json";
import { resolveLocale } from "./index";

describe("locale files", () => {
  it("de.json has every key of en.json", () => {
    const missing = Object.keys(en).filter((key) => !(key in de));
    expect(missing, `de.json is missing: ${missing.join(", ")}`).toEqual([]);
  });

  it("de.json has no keys that en.json lacks", () => {
    const extra = Object.keys(de).filter((key) => !(key in en));
    expect(extra, `de.json has keys not in en.json: ${extra.join(", ")}`).toEqual([]);
  });

  it("has no empty strings", () => {
    for (const [name, messages] of Object.entries({ en, de })) {
      for (const [key, value] of Object.entries(messages)) {
        expect(value.trim(), `${name}.${key}`).not.toBe("");
      }
    }
  });
});

describe("resolveLocale", () => {
  it("picks German for German language tags", () => {
    expect(resolveLocale("de")).toBe("de");
    expect(resolveLocale("de-AT")).toBe("de");
    expect(resolveLocale("de_CH")).toBe("de");
  });

  it("falls back to English", () => {
    expect(resolveLocale("en-GB")).toBe("en");
    expect(resolveLocale("fr-FR")).toBe("en");
    expect(resolveLocale(undefined)).toBe("en");
    expect(resolveLocale(null)).toBe("en");
  });
});

describe("svelte-i18n setup", () => {
  it("translates in both languages", async () => {
    await locale.set("de");
    expect(get(t)("home_tagline")).toBe(de.home_tagline);
    expect(document.documentElement.lang).toBe("de");
    await locale.set("en");
    expect(get(t)("home_tagline")).toBe(en.home_tagline);
    expect(document.documentElement.lang).toBe("en");
  });
});
