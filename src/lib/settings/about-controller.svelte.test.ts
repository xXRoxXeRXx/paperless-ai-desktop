import { cleanup as cleanupDom, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { get } from "svelte/store";
import { locale } from "svelte-i18n";
import { describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import cargoToml from "../../../src-tauri/Cargo.toml?raw";
import packageJson from "../../../package.json?raw";
import type { Account } from "../tauri/desktop-adapter";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import {
  AboutController,
  displayUrl,
  filterComponents,
  type LicenseList,
  loadLicenseList,
  REPOSITORY_URL,
} from "./about-controller.svelte";
import { UpdateController } from "../update/update-controller.svelte";
import InfoView from "./InfoView.svelte";
import SettingsView from "./SettingsView.svelte";
import { SettingsController } from "./settings-controller.svelte";

const ACCOUNT: Account = { kind: "paperlessAi", instanceUrl: "https://paperless.example/ai", userId: "7", displayName: "Anna Schmidt" };

const LICENSES: LicenseList = {
  rust: [
    { name: "serde", version: "1.0.228", license: "MIT OR Apache-2.0", repository: null },
    { name: "tauri", version: "2.9.5", license: "Apache-2.0 OR MIT", repository: null },
    { name: "ring", version: "0.17.14", license: "Apache-2.0 AND ISC", repository: null },
  ],
  npm: [{ name: "svelte", version: "5.57.1", license: "MIT", repository: null }],
};

function signedInFake(initial: ConstructorParameters<typeof FakeDesktopAdapter>[0] = {}) {
  return new FakeDesktopAdapter({ appVersion: "0.1.0", archiveMode: "builtin", instanceVersion: "4.9.2", ...initial });
}

describe("AboutController", () => {
  it("reads the app version and the Instance's mode and version", async () => {
    const about = new AboutController(signedInFake());
    expect(about.loaded).toBe(false);
    await about.load();
    expect(about.appVersion).toBe("0.1.0");
    expect(about.instance).toEqual({ kind: null, archiveMode: "builtin", version: "4.9.2", tikaEnabled: false });
    expect(about.loaded).toBe(true);
  });

  it("stores the Tika setting, which rescans every Watched Folder", async () => {
    const fake = signedInFake({ instanceKind: "paperlessNgx", archiveMode: null, instanceVersion: "3.5.1" });
    const about = new AboutController(fake);
    await about.load();

    await about.setTikaEnabled(true);

    expect(about.instance?.tikaEnabled).toBe(true);
    expect(fake.state.tikaEnabled).toBe(true);
    expect(fake.state.rescans).toBe(1);
    expect(about.tikaSaveFailed).toBe(false);
  });

  it("puts the Tika switch back when the setting cannot be stored", async () => {
    const fake = signedInFake({ instanceKind: "paperlessNgx", archiveMode: null });
    fake.setTikaEnabled = () => Promise.reject(new Error("database locked"));
    const about = new AboutController(fake);
    await about.load();

    await about.setTikaEnabled(true);

    expect(about.instance?.tikaEnabled).toBe(false);
    expect(about.tikaSaveFailed).toBe(true);
  });

  it("keeps the other version when one cannot be read", async () => {
    const fake = signedInFake();
    fake.getInstanceInfo = () => Promise.reject(new Error("database locked"));
    const about = new AboutController(fake);
    await about.load();
    expect(about.appVersion).toBe("0.1.0");
    expect(about.instance).toBeNull();
    expect(about.loaded).toBe(true);
  });

  it("opens the repository and says when that failed", async () => {
    const fake = signedInFake();
    const about = new AboutController(fake);
    await about.openRepository();
    expect(fake.state.repositoryOpened).toBe(1);
    expect(about.openFailed).toBe(false);

    fake.openRepository = () => Promise.reject("no browser");
    await about.openRepository();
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

describe("Settings account and Info", () => {
  async function renderWith(
    fake: FakeDesktopAdapter,
    licenses: LicenseList = LICENSES,
    signingOut = false,
    account: Account = ACCOUNT,
  ) {
    // The stored language wins over the locale set before rendering.
    fake.state.preferences.language = get(locale) === "de" ? "de" : "en";
    const controller = new SettingsController(fake, document.createElement("html"));
    await controller.load();
    const about = new AboutController(fake, async () => licenses);
    const onSignOut = vi.fn();
    const updates = new UpdateController(fake);
    render(SettingsView, { controller, about, updates, account, signingOut, onSignOut });
    return { about, onSignOut };
  }

  function renderInfo(fake: FakeDesktopAdapter, licenses: LicenseList = LICENSES) {
    render(InfoView, { about: new AboutController(fake, async () => licenses) });
  }

  it("shows the Account with Instance, archive mode and user, and signs out", async () => {
    await locale.set("en");
    const { onSignOut } = await renderWith(signedInFake({ archiveMode: "paperless" }));
    const account = within(screen.getByTestId("settings-account"));
    expect(account.getByRole("heading", { name: en.settings_account })).toBeInTheDocument();
    expect(account.getByTestId("settings-account-user")).toHaveTextContent("Anna Schmidt");
    expect(account.getByTestId("settings-account-instance")).toHaveTextContent("https://paperless.example/ai");
    expect(await account.findByText(en.main_mode_companion)).toBeInTheDocument();
    expect(account.getByText(en.settings_sign_out_hint)).toBeInTheDocument();

    await fireEvent.click(account.getByRole("button", { name: en.main_sign_out }));
    expect(onSignOut).toHaveBeenCalledOnce();
  });

  it("names Paperless-ngx with its version instead of an archive mode", async () => {
    await locale.set("en");
    const ngx: Account = { ...ACCOUNT, kind: "paperlessNgx", instanceUrl: "https://ngx3.example" };
    const fake = signedInFake({ instanceKind: "paperlessNgx", archiveMode: null, instanceVersion: "3.5.1" });
    await renderWith(fake, LICENSES, false, ngx);
    expect(await screen.findByText("Paperless-ngx 3.5.1")).toBeInTheDocument();
    expect(screen.getByText(en.settings_account_archive)).toBeInTheDocument();
    expect(screen.queryByText(en.settings_account_mode)).toBeNull();
    cleanupDom();

    await locale.set("de");
    await renderWith(signedInFake(), LICENSES, false, ACCOUNT);
    expect(await screen.findByText(de.main_mode_builtin)).toBeInTheDocument();
    expect(screen.getByText(de.settings_account_mode)).toBeInTheDocument();
    expect(screen.queryByText(de.settings_account_archive)).toBeNull();
  });

  it("offers the Tika setting for Paperless-ngx only", async () => {
    await locale.set("en");
    const fake = signedInFake({ instanceKind: "paperlessNgx", archiveMode: null, instanceVersion: "3.5.1" });
    await renderWith(fake);

    const tika = await screen.findByRole("switch", { name: en.settings_tika });
    expect(tika).not.toBeChecked();
    expect(screen.getByText(en.settings_tika_hint)).toBeInTheDocument();
    await fireEvent.click(tika);
    await waitFor(() => expect(fake.state.tikaEnabled).toBe(true));
    expect(fake.state.rescans).toBe(1);
    expect(tika).toBeChecked();
  });

  it("does not offer the Tika setting for Paperless-AI, and names it in German", async () => {
    await locale.set("en");
    await renderWith(signedInFake());
    expect(await screen.findByText(en.main_mode_builtin)).toBeInTheDocument();
    expect(screen.queryByRole("switch", { name: en.settings_tika })).toBeNull();
    cleanupDom();

    await locale.set("de");
    await renderWith(signedInFake({ instanceKind: "paperlessNgx", archiveMode: null, instanceVersion: "2.16.3" }));
    expect(await screen.findByRole("switch", { name: de.settings_tika })).toBeInTheDocument();
  });

  it("says when the archive mode is not known yet, in German", async () => {
    await locale.set("de");
    await renderWith(signedInFake({ archiveMode: null }));
    expect(await screen.findByText(de.settings_account_mode_unknown)).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: de.settings_account })).toBeInTheDocument();
  });

  it("asks before signing out of Paperless-ngx and says the token stays valid", async () => {
    await locale.set("en");
    const ngx: Account = { ...ACCOUNT, kind: "paperlessNgx", instanceUrl: "https://ngx3.example" };
    const { onSignOut } = await renderWith(signedInFake(), LICENSES, false, ngx);

    await fireEvent.click(screen.getByTestId("settings-sign-out"));
    const dialog = screen.getByRole("alertdialog", { name: en.sign_out_ngx_title });
    expect(dialog).toHaveTextContent(en.sign_out_ngx_text);
    expect(within(dialog).getByRole("button", { name: en.sign_out_ngx_cancel })).toHaveFocus();
    expect(onSignOut).not.toHaveBeenCalled();

    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(onSignOut).not.toHaveBeenCalled();

    await fireEvent.click(screen.getByTestId("settings-sign-out"));
    await fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: en.main_sign_out }));
    expect(onSignOut).toHaveBeenCalledOnce();
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });

  it("names the token in German", async () => {
    await locale.set("de");
    const ngx: Account = { ...ACCOUNT, kind: "paperlessNgx" };
    await renderWith(signedInFake(), LICENSES, false, ngx);
    await fireEvent.click(screen.getByTestId("settings-sign-out"));
    expect(screen.getByRole("alertdialog")).toHaveTextContent(de.sign_out_ngx_text);
  });

  it("disables sign out while it runs", async () => {
    await locale.set("en");
    await renderWith(signedInFake(), LICENSES, true);
    expect(screen.getByTestId("settings-sign-out")).toBeDisabled();
  });

  it("shows both versions, opens the repository and the licences", async () => {
    await locale.set("en");
    const fake = signedInFake();
    renderInfo(fake);
    const about = within(screen.getByTestId("settings-about"));
    expect(about.getByRole("heading", { name: en.app_name })).toBeInTheDocument();
    await waitFor(() => expect(about.getByTestId("settings-app-version")).toHaveTextContent("0.1.0"));
    expect(about.getByTestId("settings-instance-version")).toHaveTextContent("4.9.2");
    expect(about.getByText(en.settings_about_license_value)).toBeInTheDocument();

    await fireEvent.click(about.getByRole("button", { name: /github\.com\/xXRoxXeRXx\/paperless-ai-desktop/ }));
    expect(fake.state.repositoryOpened).toBe(1);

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

  it("shows unknown versions and a failed repository opening in German", async () => {
    await locale.set("de");
    const fake = signedInFake({ instanceVersion: null });
    fake.openRepository = () => Promise.reject("no browser");
    renderInfo(fake);
    await waitFor(() => expect(screen.getByTestId("settings-instance-version")).toHaveTextContent(de.settings_about_unknown));
    await fireEvent.click(screen.getByTestId("settings-repository"));
    expect(await screen.findByTestId("settings-open-failed")).toHaveTextContent(de.settings_about_open_failed);
  });

  it("checks for updates on request and turns the automatic check off", async () => {
    await locale.set("en");
    const fake = signedInFake();
    await renderWith(fake);
    expect(screen.getByTestId("settings-updates-status")).toHaveTextContent(en.settings_updates_none);
    await fireEvent.click(screen.getByRole("button", { name: en.settings_updates_check }));
    await waitFor(() => expect(screen.getByTestId("settings-updates-status")).toHaveTextContent(en.settings_updates_current));

    const toggle = screen.getByRole("switch", { name: en.settings_updates_auto });
    expect(toggle).toBeChecked();
    expect(toggle).toHaveAccessibleDescription(en.settings_updates_auto_hint);
    await fireEvent.click(toggle);
    await waitFor(() => expect(fake.state.preferences.checkForUpdates).toBe(false));
  });

  it("names an available version in German and opens the dialog again", async () => {
    await locale.set("de");
    const fake = signedInFake({ availableUpdate: { version: "0.2.0", notes: "", date: null } });
    const controller = new SettingsController(fake, document.createElement("html"));
    fake.state.preferences.language = "de";
    await controller.load();
    const updates = new UpdateController(fake);
    await updates.check();
    updates.later();
    render(SettingsView, { controller, about: new AboutController(fake), updates, account: ACCOUNT });
    expect(screen.getByTestId("settings-updates-status")).toHaveTextContent("Version 0.2.0 ist verfügbar.");
    await fireEvent.click(screen.getByRole("button", { name: de.settings_updates_show }));
    expect(updates.dialogOpen).toBe(true);
  });
});
