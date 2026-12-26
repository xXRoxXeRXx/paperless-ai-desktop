import { render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import type { InstanceKind, SyncStatus } from "../tauri/desktop-adapter";
import { SyncStatusController } from "./sync-status-controller.svelte";
import SyncStatusPanel from "./SyncStatusPanel.svelte";

function renderSignInRequired(instanceKind: InstanceKind, syncStatus: SyncStatus = "signInRequired") {
  const controller = new SyncStatusController(new FakeDesktopAdapter({ syncStatus }));
  void controller.load();
  return render(SyncStatusPanel, { controller, instanceUrl: "https://paperless.example", instanceKind });
}

describe("SyncStatusPanel", () => {
  it("names the credential the Instance no longer accepts", async () => {
    for (const [lang, messages] of [
      ["en", en],
      ["de", de],
    ] as const) {
      await locale.set(lang);
      for (const [instanceKind, hint, other] of [
        ["paperlessAi", messages.status_sign_in_required_hint, messages.status_sign_in_required_hint_ngx],
        ["paperlessNgx", messages.status_sign_in_required_hint_ngx, messages.status_sign_in_required_hint],
      ] as const) {
        const { unmount } = renderSignInRequired(instanceKind);
        const shown = await screen.findByTestId("sync-sign-in-required-hint");
        expect(shown).toHaveTextContent(hint.replace("{host}", "paperless.example"));
        expect(shown).not.toHaveTextContent(other.replace("{host}", "paperless.example"));
        unmount();
      }
    }
    await locale.set("en");
  });

  it("asks to sign in while signed out, although nothing is wrong with Synchronization", async () => {
    const controller = new SyncStatusController(new FakeDesktopAdapter());
    await controller.load();
    for (const [lang, messages] of [
      ["de", de],
      ["en", en],
    ] as const) {
      await locale.set(lang);
      const { unmount } = render(SyncStatusPanel, {
        controller, instanceUrl: "https://paperless.example", instanceKind: "paperlessAi", signedOut: true,
      });
      expect(screen.getByTestId("sync-status-title")).toHaveTextContent(messages.status_sign_in_required);
      expect(screen.getByTestId("sync-sign-in-required-hint")).toHaveTextContent(messages.status_signed_out_hint);
      expect(screen.getByRole("button", { name: messages.status_sign_in_again })).toBeInTheDocument();
      expect(screen.queryByTestId("sync-toggle")).not.toBeInTheDocument();
      unmount();
    }
  });

  it("never calls the API Token of a Paperless-ngx Account an API key", async () => {
    for (const lang of ["en", "de"]) {
      await locale.set(lang);
      const { unmount } = renderSignInRequired("paperlessNgx");
      const shown = await screen.findByTestId("sync-sign-in-required-hint");
      expect(shown.textContent).not.toMatch(/API key|API-Schlüssel/);
      unmount();
    }
    await locale.set("en");
  });

  it("does not blame the credentials when a proxy refuses, and offers to sign in again", async () => {
    await locale.set("en");
    const { unmount } = renderSignInRequired("paperlessAi", "proxyRefused");
    expect((await screen.findByTestId("sync-proxy-refused-hint")).textContent).not.toMatch(/API/);
    expect(screen.getByTestId("sync-status-title")).toHaveTextContent(en.status_proxy_refused);
    expect(screen.getByRole("button", { name: en.status_sign_in_again })).toBeInTheDocument();
    unmount();
  });

  it("names what is wrong with the Client Certificate and offers to sign in again", async () => {
    await locale.set("en");
    for (const [status, title] of [
      ["clientCertificateMissing", en.status_certificate_missing],
      ["clientCertificateRefused", en.status_certificate_refused],
      ["clientCertificateExpired", en.status_certificate_expired],
    ] as const) {
      const { unmount } = renderSignInRequired("paperlessAi", status);
      expect((await screen.findByTestId("sync-certificate-hint")).textContent).not.toMatch(/API/);
      expect(screen.getByTestId("sync-status-title")).toHaveTextContent(title);
      expect(screen.getByRole("button", { name: en.status_sign_in_again })).toBeInTheDocument();
      unmount();
    }
  });
});
