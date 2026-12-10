import { render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import type { InstanceKind } from "../tauri/desktop-adapter";
import { SyncStatusController } from "./sync-status-controller.svelte";
import SyncStatusPanel from "./SyncStatusPanel.svelte";

function renderSignInRequired(instanceKind: InstanceKind) {
  const controller = new SyncStatusController(new FakeDesktopAdapter({ syncStatus: "signInRequired" }));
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
});
