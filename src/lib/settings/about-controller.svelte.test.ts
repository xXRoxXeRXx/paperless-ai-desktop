import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { get } from "svelte/store";
import { locale } from "svelte-i18n";
import { describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import cargoToml from "../../../src-tauri/Cargo.toml?raw";
import packageJson from "../../../package.json?raw";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import {
  AboutController,
  displayUrl,
  filterComponents,
  ISSUES_URL,
  type LicenseList,
  loadLicenseList,
  REPOSITORY_URL,
} from "./about-controller.svelte";
import { UpdateController } from "../update/update-controller.svelte";
import InfoView from "./InfoView.svelte";
import { LogsController } from "./logs-controller.svelte";
import SettingsView from "./SettingsView.svelte";
import { SettingsController } from "./settings-controller.svelte";

const LICENSES: LicenseList = {
  rust: [
    { name: "serde", version: "1.0.228", license: "MIT OR Apache-2.0", repository: null },
    { name: "tauri", version: "2.9.5", license: "Apache-2.0 OR MIT", repository: null },
    { name: "ring", version: "0.17.14", license: "Apache-2.0 AND ISC", repository: null },
  ],
  npm: [{ name: "svelte", version: "5.57.1", license: "MIT", repository: null }],
};

/** Stores the UI language as Settings would. */
async function storeLanguage(fake: FakeDesktopAdapter, language: "de" | "en") {
  await fake.setPreferences({ ...(await fake.getPreferences()), language });
}

function signedInFake(initial: ConstructorParameters<typeof FakeDesktopAdapter>[0] = {}) {
  return new FakeDesktopAdapter({ appVersion: "0.1.0", ...initial });
}

describe("AboutController", () => {
  it("reads the app version", async () => {
    const about = new AboutController(signedInFake());
    expect(about.loaded).toBe(false);
    await about.load();
    expect(about.appVersion).toBe("0.1.0");
    expect(about.loaded).toBe(true);
  });

  it("shows an app version that cannot be read as unknown", async () => {
    const fake = signedInFake();
    fake.failAlways("getAppVersion", new Error("no backend"));
    const about = new AboutController(fake);
    await about.load();
    expect(about.appVersion).toBeNull();
    expect(about.loaded).toBe(true);
  });

  it("opens the repository and issues and says when that failed", async () => {
    const fake = signedInFake();
    const openRepository = vi.spyOn(fake, "openRepository");
    const openIssues = vi.spyOn(fake, "openIssues");
    const about = new AboutController(fake);
    await about.openRepository();
    expect(openRepository).toHaveBeenCalledOnce();
    expect(about.openFailed).toBe(false);

    fake.failNext("openRepository", "no browser");
    await about.openRepository();
    expect(about.openFailed).toBe(true);

    await about.openIssues();
    expect(openIssues).toHaveBeenCalledOnce();
    expect(about.openFailed).toBe(false);

    fake.failNext("openIssues", "no browser");
    await about.openIssues();
    expect(about.openFailed).toBe(true);
  });

  it("reads the licence list once, when it is first opened", async () => {
    const load = vi.fn(async () => LICENSES);
    const about = new AboutController(signedInFake(), load);
    await about.toggleLicenses();
    expect(about.licensesOpen).toBe(true);
    expect(about.rustComponents).toHaveLength(3);
    await about.toggleLicenses();
    await about.toggleLicenses();
    expect(load).toHaveBeenCalledOnce();

    about.licenseQuery = "isc";
    expect(about.rustComponents.map((component) => component.name)).toEqual(["ring"]);
    expect(about.npmComponents).toEqual([]);
  });

  it("says when the licence list cannot be read and tries again next time", async () => {
    const load = vi.fn().mockRejectedValueOnce(new Error("chunk missing")).mockResolvedValueOnce(LICENSES);
    const about = new AboutController(signedInFake(), load);
    await about.toggleLicenses();
    expect(about.licensesFailed).toBe(true);
    await about.toggleLicenses();
    await about.toggleLicenses();
    expect(about.licensesFailed).toBe(false);
    expect(about.licenses).toEqual(LICENSES);
  });
});

describe("about helpers", () => {
  it("filters by name or licence, case ignored", () => {
    expect(filterComponents(LICENSES.rust, "  ").map((c) => c.name)).toEqual(["serde", "tauri", "ring"]);
    expect(filterComponents(LICENSES.rust, "TAU").map((c) => c.name)).toEqual(["tauri"]);
    expect(filterComponents(LICENSES.rust, "apache").map((c) => c.name)).toEqual(["serde", "tauri", "ring"]);
  });

  it("shows an address without its scheme", () => {
    expect(displayUrl(REPOSITORY_URL)).toBe("github.com/xXRoxXeRXx/paperless-ai-desktop");
    expect(displayUrl(ISSUES_URL)).toBe("github.com/xXRoxXeRXx/paperless-ai-desktop/issues");
    expect(displayUrl("http://example.com/")).toBe("example.com");
  });

  it("names the repository the backend opens", () => {
    expect(cargoToml).toContain(`repository = "${REPOSITORY_URL}"`);
  });
});

describe("generated licence list", () => {
  it("lists every direct dependency, so a new one needs `npm run licenses`", async () => {
    const list = await loadLicenseList();
    const rust = new Set(list.rust.map((component) => component.name));
    const npm = new Set(list.npm.map((component) => component.name));

    // The `[dependencies]` tables only: build and dev dependencies are not shipped.
    const sections = cargoToml.split(/^\[/m).filter((section: string) => /^(target\.[^\]]+\.)?dependencies\]/.test(section));
    const crates = sections.flatMap((section: string) =>
      section
        .split(/\r?\n/)
        .slice(1)
        .map((line: string) => /^([A-Za-z0-9_-]+)\s*=/.exec(line)?.[1])
        .filter((name): name is string => Boolean(name)),
    );
    expect(crates.length).toBeGreaterThan(10);
    expect(crates.filter((name) => !rust.has(name))).toEqual([]);

    const manifest = JSON.parse(packageJson) as { dependencies: Record<string, string> };
    const packages = [...Object.keys(manifest.dependencies), "svelte"];
    expect(packages.filter((name) => !npm.has(name))).toEqual([]);

    for (const component of [...list.rust, ...list.npm]) expect(component.license).not.toBe("unknown");
  });
});

describe("Settings and Info", () => {
  async function renderSettings(fake: FakeDesktopAdapter) {
    // The stored language wins over the locale set before rendering.
    await storeLanguage(fake, get(locale) === "de" ? "de" : "en");
    const controller = new SettingsController(fake, document.createElement("html"));
    await controller.load();
    render(SettingsView, { controller, updates: new UpdateController(fake) });
  }

  function renderInfo(fake: FakeDesktopAdapter, licenses: LicenseList = LICENSES) {
    render(InfoView, { about: new AboutController(fake, async () => licenses), logs: new LogsController(fake) });
  }

  it("shows the version, opens the repository, issues and the licences", async () => {
    await locale.set("en");
    const fake = signedInFake();
    const openRepository = vi.spyOn(fake, "openRepository");
    const openIssues = vi.spyOn(fake, "openIssues");
    renderInfo(fake);
    const about = within(screen.getByTestId("settings-about"));
    expect(about.getByRole("heading", { name: en.app_name })).toBeInTheDocument();
    await waitFor(() => expect(about.getByTestId("settings-app-version")).toHaveTextContent("0.1.0"));
    expect(about.getByText(en.settings_about_license_value)).toBeInTheDocument();

    await fireEvent.click(about.getByTestId("settings-repository"));
    expect(openRepository).toHaveBeenCalledOnce();

    await fireEvent.click(about.getByTestId("settings-issues"));
    expect(openIssues).toHaveBeenCalledOnce();

    const toggle = about.getByTestId("settings-licenses-toggle");
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    await fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    const rust = await about.findByRole("list", { name: "Rust crates (3)" });
    expect(within(rust).getAllByRole("listitem")).toHaveLength(3);
    expect(about.getByRole("list", { name: "npm packages (1)" })).toBeInTheDocument();

    await fireEvent.input(about.getByTestId("settings-licenses-filter"), { target: { value: "serde" } });
    expect(within(about.getByRole("list", { name: "Rust crates (1)" })).getByText("serde")).toBeInTheDocument();
    expect(about.getByText(en.settings_licenses_none)).toBeInTheDocument();

    await fireEvent.click(toggle);
    expect(about.queryByTestId("settings-licenses")).not.toBeInTheDocument();
  });

  it("shows an unknown version and a failed repository opening in German", async () => {
    await locale.set("de");
    const fake = signedInFake();
    fake.failAlways("getAppVersion");
    fake.failAlways("openRepository", "no browser");
    renderInfo(fake);
    await waitFor(() => expect(screen.getByTestId("settings-app-version")).toHaveTextContent(de.settings_about_unknown));
    await fireEvent.click(screen.getByTestId("settings-repository"));
    expect(await screen.findByTestId("settings-open-failed")).toHaveTextContent(de.settings_about_open_failed);
  });

  it("opens the log folder and says when it could not, in both languages", async () => {
    await locale.set("en");
    const fake = signedInFake();
    const openLogFolder = vi.spyOn(fake, "openLogFolder");
    renderInfo(fake);
    expect(screen.getByText(en.logs_files_hint)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: en.logs_files_open }));
    expect(openLogFolder).toHaveBeenCalledOnce();

    await locale.set("de");
    fake.failNext("openLogFolder", new Error("no file manager"));
    await fireEvent.click(screen.getByRole("button", { name: de.logs_files_open }));
    expect(await screen.findByTestId("logs-folder-failed")).toHaveTextContent(de.logs_files_failed);
  });

  it("shows no updates in the copy from the Microsoft Store", async () => {
    const fake = signedInFake({ updatesItself: false });
    const controller = new SettingsController(fake);
    await controller.load();
    const updates = new UpdateController(fake);
    await updates.load();
    render(SettingsView, { controller, updates });
    expect(screen.getByTestId("settings")).toBeInTheDocument();
    expect(screen.queryByTestId("settings-updates")).not.toBeInTheDocument();
  });

  it("checks for updates on request and turns the automatic check off", async () => {
    await locale.set("en");
    const fake = signedInFake();
    await renderSettings(fake);
    expect(screen.getByTestId("settings-updates-status")).toHaveTextContent(en.settings_updates_none);
    await fireEvent.click(screen.getByRole("button", { name: en.settings_updates_check }));
    await waitFor(() => expect(screen.getByTestId("settings-updates-status")).toHaveTextContent(en.settings_updates_current));

    const toggle = screen.getByRole("switch", { name: en.settings_updates_auto });
    expect(toggle).toBeChecked();
    expect(toggle).toHaveAccessibleDescription(en.settings_updates_auto_hint);
    await fireEvent.click(toggle);
    await waitFor(async () => expect((await fake.getPreferences()).checkForUpdates).toBe(false));
  });

  it("names an available version in German and opens the dialog again", async () => {
    await locale.set("de");
    const fake = signedInFake({ availableUpdate: { version: "0.2.0", notes: "", date: null } });
    const controller = new SettingsController(fake, document.createElement("html"));
    await storeLanguage(fake, "de");
    await controller.load();
    const updates = new UpdateController(fake);
    await updates.check();
    updates.later();
    render(SettingsView, { controller, updates });
    expect(screen.getByTestId("settings-updates-status")).toHaveTextContent("Version 0.2.0 ist verfügbar.");
    await fireEvent.click(screen.getByRole("button", { name: de.settings_updates_show }));
    expect(updates.dialogOpen).toBe(true);
  });
});
