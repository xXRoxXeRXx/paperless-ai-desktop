import { afterEach, describe, expect, it } from "vitest";
import { applyAppearance } from "./tokens";

describe("applyAppearance", () => {
  const root = document.documentElement;
  afterEach(() => {
    delete root.dataset.theme;
    delete root.dataset.accent;
  });

  it("sets theme and accent as data attributes", () => {
    applyAppearance(root, "dark", "green");
    expect(root.getAttribute("data-theme")).toBe("dark");
    expect(root.getAttribute("data-accent")).toBe("green");
  });

  it("removes the accent attribute for the default iris accent", () => {
    applyAppearance(root, "light", "blue");
    applyAppearance(root, "light", "iris");
    expect(root.hasAttribute("data-accent")).toBe(false);
  });
});
