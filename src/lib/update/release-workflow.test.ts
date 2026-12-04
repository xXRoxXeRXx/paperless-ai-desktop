import { describe, expect, it } from "vitest";
import ciWorkflow from "../../../.github/workflows/ci.yml?raw";
import releaseWorkflow from "../../../.github/workflows/release.yml?raw";
import cargoToml from "../../../src-tauri/Cargo.toml?raw";
import tauriConf from "../../../src-tauri/tauri.conf.json?raw";
import packageJson from "../../../package.json?raw";

// The release workflow is only run by GitHub on a tag; these checks catch the mistakes that would
// otherwise surface there: a missing platform, unsigned updates, a published (not draft) release,
// or versions that disagree so the tag check refuses.

describe("release workflow", () => {
  it("runs on v* tags only", () => {
    expect(releaseWorkflow).toMatch(/on:\n {2}push:\n {4}tags:\n {6}- "v\*"\n\n/);
    expect(releaseWorkflow).not.toContain("workflow_dispatch");
  });

  it("builds NSIS, a universal dmg, deb and AppImage with tauri-action", () => {
    expect(releaseWorkflow).toContain("platform: windows-latest\n            args: --bundles nsis");
    expect(releaseWorkflow).toContain("args: --target universal-apple-darwin --bundles app,dmg");
    expect(releaseWorkflow).toContain("rust-targets: aarch64-apple-darwin,x86_64-apple-darwin");
    expect(releaseWorkflow).toContain("platform: ubuntu-22.04\n            args: --bundles deb,appimage");
    expect(releaseWorkflow).toContain("uses: tauri-apps/tauri-action@v0");
    expect(releaseWorkflow).toContain("args: ${{ matrix.args }} -- --locked");
  });

  it("signs updater artifacts from secrets and writes latest.json into a draft release", () => {
    expect(releaseWorkflow).toContain("TAURI_SIGNING_PRIVATE_KEY: ${{ secrets.TAURI_SIGNING_PRIVATE_KEY }}");
    expect(releaseWorkflow).toContain(
      "TAURI_SIGNING_PRIVATE_KEY_PASSWORD: ${{ secrets.TAURI_SIGNING_PRIVATE_KEY_PASSWORD }}",
    );
    expect(releaseWorkflow).toContain("draft: true");
    expect(releaseWorkflow).toContain("releaseId: ${{ needs.create-release.outputs.release_id }}");
    expect(releaseWorkflow).toContain("includeUpdaterJson: true");
    expect(JSON.parse(tauriConf).bundle.createUpdaterArtifacts).toBe(true);
  });

  it("does not code-sign or notarize", () => {
    for (const secret of ["APPLE_CERTIFICATE", "APPLE_ID", "WINDOWS_CERTIFICATE", "signCommand"]) {
      expect(releaseWorkflow).not.toContain(secret);
    }
  });

  it("runs the CI checks before building", () => {
    expect(ciWorkflow).toContain("  workflow_call:\n");
    expect(releaseWorkflow).toContain("uses: ./.github/workflows/ci.yml");
    expect(releaseWorkflow).toMatch(/create-release:\n(.*\n)*? {4}needs: checks\n/);
  });

  it("finds the same version in tauri.conf.json, package.json and Cargo.toml", () => {
    const version = JSON.parse(tauriConf).version;
    expect(JSON.parse(packageJson).version).toBe(version);
    expect(cargoToml).toMatch(new RegExp(`^version = "${version.replaceAll(".", "\\.")}"$`, "m"));
  });
});
