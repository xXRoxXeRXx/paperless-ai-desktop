import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/svelte";
import { afterEach } from "vitest";
import "./src/lib/i18n";

// jsdom has no modal dialogs: this only opens the dialog, without making the page behind it inert.
HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
  this.open = true;
};

// Vitest runs without globals, so Testing Library cannot register its own cleanup.
afterEach(() => cleanup());
