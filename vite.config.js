// Tauri has no Node.js server for SSR, so adapter-static with an index.html fallback runs the
// frontend as a single-page app. See https://v2.tauri.app/start/frontend/sveltekit/
import adapter from "@sveltejs/adapter-static";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";
import { sveltekit } from "@sveltejs/kit/vite";
import tailwindcss from "@tailwindcss/vite";
import { configDefaults } from "vitest/config";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig(async () => ({
  plugins: [
    sveltekit({
      preprocess: vitePreprocess(),
      adapter: adapter({ fallback: "index.html" }),
    }),
    tailwindcss(),
  ],
  resolve: {
    conditions: ["browser"],
  },

  // Tauri dev: keep Rust errors visible, use a fixed port, and ignore src-tauri.
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
  test: {
    environment: "jsdom",
    setupFiles: ["./vitest-setup.ts"],
    // Vitest empties CSS files; csp.test.ts reads this one.
    css: { include: [/app\.css\?raw$/] },
    exclude: [...configDefaults.exclude, "**/src-tauri/**"],
  },
}));
