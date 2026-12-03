import { render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import Page from "./+page.svelte";

describe("app shell", () => {
  it("renders the root element with English copy", async () => {
    await locale.set("en");
    render(Page);
    expect(await screen.findByText(en.home_tagline)).toBeInTheDocument();
    expect(screen.getByTestId("app-root")).toBeInTheDocument();
  });

  it("renders German copy", async () => {
    await locale.set("de");
    render(Page);
    expect(await screen.findByText(de.home_tagline)).toBeInTheDocument();
  });
});
