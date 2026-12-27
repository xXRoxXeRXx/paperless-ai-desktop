import { describe, expect, it } from "vitest";
import ciWorkflowFile from "../../../.github/workflows/ci.yml?raw";
import releaseWorkflowFile from "../../../.github/workflows/release.yml?raw";
import cargoToml from "../../../src-tauri/Cargo.toml?raw";
import tauriConf from "../../../src-tauri/tauri.conf.json?raw";
import packageJson from "../../../package.json?raw";
import readme from "../../../README.md?raw";

const releaseNotes = import.meta.glob<string>("../../../docs/releases/*.md", { query: "?raw", import: "default", eager: true });

// Windows checkouts may turn LF into CRLF; the assertions below compare multi-line text.
const lf = (text: string) => text.replaceAll("\r\n", "\n");
const ciWorkflow = lf(ciWorkflowFile);
const releaseWorkflow = lf(releaseWorkflowFile);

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
    expect(releaseWorkflow).toContain("uses: tauri-apps/tauri-action@");
    expect(releaseWorkflow).toContain("args: ${{ matrix.args }} -- --locked");
  });

  it("pins every third-party action to a commit, here and in CI", () => {
    for (const workflow of [releaseWorkflow, ciWorkflow]) {
      const actions = [...workflow.matchAll(/uses: (.+)/g)].map((match) => match[1]).filter((action) => !action.startsWith("./"));
      expect(actions.length).toBeGreaterThan(0);
      for (const action of actions) {
        // The comment names the release the commit belongs to.
        expect(action).toMatch(/^[\w./-]+@[0-9a-f]{40} # v\d/);
      }
    }
  });

  it("builds the signed installers without a Rust cache", () => {
    expect(releaseWorkflow).not.toContain("uses: Swatinem/rust-cache");
  });

  it("signs updater artifacts from secrets and writes latest.json into a draft release", () => {
    expect(releaseWorkflow).toContain("TAURI_SIGNING_PRIVATE_KEY: ${{ secrets.TAURI_SIGNING_PRIVATE_KEY }}");
    expect(releaseWorkflow).toContain(
      "TAURI_SIGNING_PRIVATE_KEY_PASSWORD: ${{ secrets.TAURI_SIGNING_PRIVATE_KEY_PASSWORD }}",
    );
    expect(releaseWorkflow).toContain("draft: true");
    expect(releaseWorkflow).toContain("releaseId: ${{ needs.create-release.outputs.release_id }}");
    expect(releaseWorkflow).toContain("uploadUpdaterJson: true");
    expect(JSON.parse(tauriConf).bundle.createUpdaterArtifacts).toBe(true);
  });

  it("has release notes for this version and passes them to the release and latest.json", () => {
    const notes = releaseNotes[`../../../docs/releases/${JSON.parse(tauriConf).version}.md`];
    expect(notes?.trim()).toBeTruthy();
    // The update dialog shows plain text.
    expect(notes).not.toMatch(/\*\*|\]\(|^#/m);
    expect(releaseWorkflow).toContain("body: notes,");
    expect(releaseWorkflow).toContain("releaseBody: ${{ needs.create-release.outputs.notes }}");
  });

  it("does not code-sign or notarize", () => {
    for (const secret of ["APPLE_CERTIFICATE", "APPLE_ID", "WINDOWS_CERTIFICATE", "signCommand"]) {
      expect(releaseWorkflow).not.toContain(secret);
    }
  });

  it("packs the Microsoft Store package only with its identity, and not into the release", () => {
    expect(releaseWorkflow.match(/if: runner\.os == 'Windows' && vars\.MSIX_IDENTITY_NAME != ''/g)).toHaveLength(2);
    expect(releaseWorkflow).toContain("./scripts/package-msix.ps1");
    expect(releaseWorkflow).not.toContain("gh release upload");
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

describe("README", () => {
  it("names the release assets the workflow builds", () => {
    for (const asset of ["_x64-setup.exe", "_universal.dmg", "_amd64.deb", "_amd64.AppImage"]) {
      // GitHub replaces the space of the product name with a dot when an asset is uploaded.
      expect(readme).toContain(`Paperless-AI.Desktop_<version>${asset}`);
    }
  });

  it("explains the warnings, the requirement and the duplicate setting", () => {
    expect(readme).toContain("**More info**, then **Run anyway**");
    expect(readme).toContain("xattr -dr com.apple.quarantine");
    expect(readme).toContain("version 4.9.0 or newer");
    expect(readme).toContain("PAPERLESS_CONSUMER_DELETE_DUPLICATES=true");
  });

  it("explains both kinds of Instance", () => {
    expect(readme).toContain("**2.16 or newer**");
    expect(readme).toContain("From 3.0");
    expect(readme).toContain("**My Profile**");
    expect(readme).toContain("**API Auth Token**");
    expect(readme).toContain("**Paperless-AI in Companion Mode**");
    expect(readme).toContain("**Known gap after a crash.**");
  });

  it("links the glossary, the ADRs and the upstream issues", () => {
    expect(readme).toContain("](GLOSSARY.md)");
    expect(readme).toContain("](docs/adr/)");
    for (const issue of [1080, 1081, 1082]) {
      expect(readme).toContain(`https://github.com/clusterzx/paperless-ai/issues/${issue}`);
    }
  });
});
