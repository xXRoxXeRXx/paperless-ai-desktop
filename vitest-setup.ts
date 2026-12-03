import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/svelte";
import { afterEach } from "vitest";
import "./src/lib/i18n";

// Vitest runs without globals, so Testing Library cannot register its own cleanup.
afterEach(() => cleanup());
