import { render, screen } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import Page from "./+page.svelte";

describe("app shell", () => {
  it("renders the root element", () => {
    render(Page);
    expect(screen.getByTestId("app-root")).toBeInTheDocument();
  });
});
