import { fireEvent, render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import Dropdown from "./Dropdown.svelte";

const OPTIONS = ["apple", "banana", "blueberry", "cherry"];

function renderDropdown(value = "banana") {
  const label = document.createElement("span");
  label.id = "fruit";
  label.textContent = "Fruit";
  document.body.append(label);
  const onChange = vi.fn();
  const { rerender } = render(Dropdown<string>, {
    value,
    options: OPTIONS,
    label: (option: string) => option.toUpperCase(),
    onChange,
    labelledBy: "fruit",
  });
  const field = screen.getByRole("combobox", { name: "Fruit" });
  field.focus();
  return { field, onChange, rerender, press: (key: string) => fireEvent.keyDown(field, { key }) };
}

const active = (field: HTMLElement) => document.getElementById(field.getAttribute("aria-activedescendant") ?? "");

afterEach(() => {
  document.getElementById("fruit")?.remove();
  vi.restoreAllMocks();
});

describe("Dropdown", () => {
  it("shows only the current choice until it is opened", async () => {
    const { field, rerender } = renderDropdown();
    expect(field).toHaveTextContent("BANANA");
    expect(field).toHaveAttribute("tabindex", "0");
    expect(field).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();

    await fireEvent.click(field);
    expect(field).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("listbox", { name: "Fruit" })).toHaveAttribute("id", field.getAttribute("aria-controls"));
    expect(screen.getAllByRole("option").map((option) => option.textContent?.trim())).toEqual([
      "APPLE",
      "BANANA",
      "BLUEBERRY",
      "CHERRY",
    ]);
    expect(screen.getByRole("option", { selected: true })).toHaveTextContent("BANANA");

    await rerender({ value: "cherry" });
    expect(field).toHaveTextContent("CHERRY");
  });

  it("chooses with a click and closes", async () => {
    const { field, onChange } = renderDropdown();
    await fireEvent.click(field);
    await fireEvent.click(screen.getByRole("option", { name: "CHERRY" }));
    expect(onChange).toHaveBeenCalledExactlyOnceWith("cherry");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    expect(field).toHaveFocus();
  });

  it("reports nothing when the current choice is chosen again", async () => {
    const { field, onChange } = renderDropdown();
    await fireEvent.click(field);
    await fireEvent.click(screen.getByRole("option", { name: "BANANA" }));
    expect(onChange).not.toHaveBeenCalled();
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
  });

  it.each(["Enter", " ", "ArrowDown", "ArrowUp"])("opens with the key '%s' on the current choice", async (key) => {
    const { field, onChange, press } = renderDropdown();
    await press(key);
    expect(active(field)).toHaveTextContent("BANANA");
    expect(onChange).not.toHaveBeenCalled();
  });

  it.each(["Enter", " "])("moves with the arrow keys and chooses with '%s'", async (key) => {
    const { field, onChange, press } = renderDropdown();
    await press("ArrowDown");
    await press("ArrowDown");
    expect(active(field)).toHaveTextContent("BLUEBERRY");
    await press("ArrowUp");
    await press("ArrowUp");
    await press("ArrowUp");
    expect(active(field)).toHaveTextContent("APPLE");
    expect(onChange).not.toHaveBeenCalled();
    await press(key);
    expect(onChange).toHaveBeenCalledExactlyOnceWith("apple");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
  });

  it("jumps with Home, End and the first letter", async () => {
    const { field, press } = renderDropdown();
    await press("Enter");
    await press("End");
    expect(active(field)).toHaveTextContent("CHERRY");
    await press("ArrowDown");
    expect(active(field)).toHaveTextContent("CHERRY");
    await press("Home");
    expect(active(field)).toHaveTextContent("APPLE");
    await press("b");
    expect(active(field)).toHaveTextContent("BANANA");
    await press("b");
    expect(active(field)).toHaveTextContent("BLUEBERRY");
    await press("x");
    expect(active(field)).toHaveTextContent("BLUEBERRY");
  });

  it("closes with Escape without a change, and keeps that Escape from a dialog around it", async () => {
    const { onChange, press } = renderDropdown();
    await press("Enter");
    await press("ArrowDown");
    // fireEvent returns false when the default was prevented, which is what Modal looks at.
    expect(await press("Escape")).toBe(false);
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    expect(onChange).not.toHaveBeenCalled();
    expect(await press("Escape")).toBe(true);
  });

  it("closes without a change when the focus leaves it", async () => {
    const { field, onChange, press } = renderDropdown();
    await press("Enter");
    await press("ArrowDown");
    await fireEvent.blur(field);
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    expect(onChange).not.toHaveBeenCalled();
  });

  it.each([
    { name: "downwards when it fits", top: 100, above: false, maxHeight: "456px" },
    { name: "upwards when there is more room", top: 500, above: true, maxHeight: "492px" },
  ])("opens $name", async ({ top, above, maxHeight }) => {
    vi.spyOn(window, "innerHeight", "get").mockReturnValue(600);
    vi.spyOn(Element.prototype, "scrollHeight", "get").mockReturnValue(300);
    const { field } = renderDropdown();
    vi.spyOn(field, "getBoundingClientRect").mockReturnValue(new DOMRect(0, top, 160, 36));
    await fireEvent.click(field);
    const list = screen.getByRole("listbox");
    expect(list).toHaveClass(above ? "bottom-full" : "top-full");
    expect(list).toHaveStyle({ maxHeight });
  });
});
