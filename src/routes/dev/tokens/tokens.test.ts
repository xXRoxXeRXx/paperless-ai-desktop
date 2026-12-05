import { afterEach, describe, expect, it } from "vitest";
import { applyAppearance } from "./tokens";

describe("applyAppearance", () => {
  const root = document.documentElement;
  afterEach(() => {
    delete root.dataset.theme;
  });

  it("sets the theme as a data attribute", () => {
    applyAppearance(root, "dark");
    expect(root.getAttribute("data-theme")).toBe("dark");
  });
});
