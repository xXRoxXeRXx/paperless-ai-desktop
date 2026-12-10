import { render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { afterEach, describe, expect, it } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import type { InstanceKind } from "../tauri/desktop-adapter";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import { ActivityController } from "./activity-controller.svelte";
import { LogsController } from "./logs-controller.svelte";
import LogsView from "./LogsView.svelte";

function renderLogs(instanceKind: InstanceKind) {
  const fake = new FakeDesktopAdapter();
  render(LogsView, { activity: new ActivityController(fake), logs: new LogsController(fake), instanceKind });
}

describe("LogsView", () => {
  afterEach(() => locale.set("en"));

  it("names only the credentials of the Account's kind of Instance", async () => {
    for (const [lang, messages] of [
      ["en", en],
      ["de", de],
    ] as const) {
      await locale.set(lang);
      renderLogs("paperlessAi");
      expect(screen.getByTestId("logs-files-hint")).toHaveTextContent(messages.logs_files_hint);
      document.body.innerHTML = "";
      renderLogs("paperlessNgx");
      const hint = screen.getByTestId("logs-files-hint");
      expect(hint).toHaveTextContent(messages.logs_files_hint_ngx);
      expect(hint.textContent).not.toMatch(/API key|API-Schlüssel|password|Passw/i);
      document.body.innerHTML = "";
    }
  });
});
