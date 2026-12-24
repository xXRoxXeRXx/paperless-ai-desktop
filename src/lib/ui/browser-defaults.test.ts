import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { suppressBrowserDefaults } from "./browser-defaults.ts";

let restore: () => void;

beforeEach(() => {
  restore = suppressBrowserDefaults();
});

afterEach(() => {
  restore();
  document.body.innerHTML = "";
});

/** Puts `html` on the page and returns its first element. */
function element(html: string): Element {
  document.body.innerHTML = html;
  return document.body.firstElementChild!;
}

/** Whether the web view still acts on the event. */
function allowed(target: Element, event: Event): boolean {
  return target.dispatchEvent(event);
}

const menu = () => new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
const key = (init: KeyboardEventInit) => new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });

describe("the context menu", () => {
  it.each([
    "<p>Text</p>",
    "<button>Save</button>",
    "<a href='/'>Link</a>",
    "<dialog open>Dialog</dialog>",
    "<input />",
    "<input type='password' />",
    "<textarea></textarea>",
  ])("does not open on %s", (html) => {
    expect(allowed(element(html), menu())).toBe(false);
  });

  it("does not open where a component stops the event", () => {
    const button = element("<button>Save</button>");
    button.addEventListener("contextmenu", (event) => event.stopPropagation());
    expect(allowed(button, menu())).toBe(false);
  });
});

describe("the keyboard", () => {
  const reloads: KeyboardEventInit[] = [
    { key: "F5" },
    { key: "F5", ctrlKey: true },
    { key: "F5", shiftKey: true },
    { key: "r", code: "KeyR", ctrlKey: true },
    { key: "R", code: "KeyR", ctrlKey: true, shiftKey: true },
    { key: "r", code: "KeyR", metaKey: true },
    { key: "R", code: "KeyR", metaKey: true, shiftKey: true },
    { key: "к", code: "KeyR", ctrlKey: true },
    { key: "r", code: "KeyO", ctrlKey: true },
    { key: "BrowserRefresh" },
  ];

  it.each(reloads)("does not reload with %o, also in a text field", (init) => {
    expect(allowed(element("<p>Text</p>"), key(init))).toBe(false);
    expect(allowed(element("<input />"), key(init))).toBe(false);
  });

  const others: KeyboardEventInit[] = [
    { key: "r", code: "KeyR" },
    { key: "R", code: "KeyR", shiftKey: true },
    { key: "®", code: "KeyR", ctrlKey: true, altKey: true },
    { key: "p", code: "KeyR", ctrlKey: true },
    ...["a", "c", "v", "x", "z"].map((letter) => ({ key: letter, code: `Key${letter.toUpperCase()}`, ctrlKey: true })),
    { key: "Tab" },
    { key: "Escape" },
  ];

  it.each(others)("leaves %o alone", (init) => {
    expect(allowed(element("<input />"), key(init))).toBe(true);
  });
});

it("turns everything on again", () => {
  restore();
  const text = element("<p>Text</p>");
  expect(allowed(text, menu())).toBe(true);
  expect(allowed(text, key({ key: "F5" }))).toBe(true);
});
