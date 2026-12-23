import { describe, expect, it } from "vitest";
import tauriConf from "../../src-tauri/tauri.conf.json?raw";
import appCss from "../app.css?raw";
import appHtml from "../app.html?raw";

const components = import.meta.glob<string>("../**/*.svelte", { query: "?raw", import: "default", eager: true });

// The CSP of the installed app blocks style attributes written in HTML. `npm run dev` and
// `tauri dev` do not show that: Vite needs inline styles there (devCsp).
describe("Content Security Policy", () => {
  it("allows no inline styles or scripts in the installed app", () => {
    const { csp } = JSON.parse(tauriConf).app.security;
    expect(csp).toContain("style-src 'self';");
    expect(csp).toContain("script-src 'self';");
    expect(csp).not.toContain("unsafe");
  });

  it("finds no fixed style attribute in the markup", () => {
    expect(Object.keys(components).length).toBeGreaterThan(10);
    // A style with an expression is fine: Svelte sets it through the CSSOM, which the CSP allows.
    for (const [file, markup] of Object.entries({ ...components, "app.html": appHtml })) {
      expect(markup.match(/\sstyle=("[^"{]*"|'[^'{]*')/g), file).toBeNull();
    }
  });

  it("hides SvelteKit's announcer, whose own inline style is blocked", () => {
    expect(appCss).toMatch(/#svelte-announcer \{\s*@apply sr-only/);
  });
});
