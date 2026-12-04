// Writes src/lib/settings/licenses.json: the open-source components the app is built from, with
// their licences, for Settings → About. Run `npm run licenses` after changing a dependency; a test
// fails when a direct dependency is missing from the list.
//
// Rust: every crate in the normal dependency tree for all targets (`cargo tree -e normal`), so the
// list is the same on Windows, macOS and Linux. npm: every package in package-lock.json that is not
// a dev dependency, plus the Svelte runtime, which is compiled into the app.

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const output = join(root, "src", "lib", "settings", "licenses.json");

function rustComponents() {
  const tree = execFileSync(
    "cargo",
    ["tree", "-e", "normal", "--target", "all", "--prefix", "none", "--format", "{p}\t{l}\t{r}"],
    { cwd: join(root, "src-tauri"), encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
  );
  const own = JSON.parse(readFileSync(join(root, "package.json"), "utf8")).name;
  const components = new Map();
  for (const line of tree.split(/\r?\n/)) {
    const [pkg, license = "", repository = ""] = line.replace(/ \(\*\)$/, "").split("\t");
    // `name v1.2.3` or `name v1.2.3 (path)` for local crates.
    const match = /^(\S+) v(\S+)/.exec(pkg ?? "");
    if (!match || match[1] === own) continue;
    const [, name, version] = match;
    components.set(`${name}@${version}`, {
      name,
      version,
      license: license.trim() || "unknown",
      repository: repository.trim().replace(/ \(\*\)$/, "") || null,
    });
  }
  return [...components.values()];
}

function npmComponents() {
  const lock = JSON.parse(readFileSync(join(root, "package-lock.json"), "utf8"));
  const components = new Map();
  for (const [path, entry] of Object.entries(lock.packages)) {
    if (!path) continue;
    const name = path.slice(path.lastIndexOf("node_modules/") + "node_modules/".length);
    // Platform binaries of build tools are never part of the app.
    if (entry.optional) continue;
    if (entry.dev && name !== "svelte") continue;
    components.set(`${name}@${entry.version}`, {
      name,
      version: entry.version,
      license: entry.license ?? "unknown",
      repository: repositoryOf(path),
    });
  }
  return [...components.values()];
}

function repositoryOf(path) {
  try {
    const manifest = JSON.parse(readFileSync(join(root, path, "package.json"), "utf8"));
    const url = typeof manifest.repository === "string" ? manifest.repository : manifest.repository?.url;
    if (!url) return manifest.homepage ?? null;
    return url
      .replace(/^git\+/, "")
      .replace(/^git:\/\//, "https://")
      .replace(/^github:/, "https://github.com/")
      .replace(/\.git$/, "");
  } catch {
    return null;
  }
}

const byName = (a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version);
const licenses = {
  rust: rustComponents().sort(byName),
  npm: npmComponents().sort(byName),
};
// One component per line keeps the file small and its diffs readable.
const lines = (list) => list.map((component) => `  ${JSON.stringify(component)}`).join(",\n");
writeFileSync(output, `{\n "rust": [\n${lines(licenses.rust)}\n ],\n "npm": [\n${lines(licenses.npm)}\n ]\n}\n`);
console.log(`${licenses.rust.length} Rust crates, ${licenses.npm.length} npm packages -> ${output}`);
