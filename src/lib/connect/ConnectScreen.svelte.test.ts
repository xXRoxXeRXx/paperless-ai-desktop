import { fireEvent, render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { beforeEach, describe, expect, it } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import type { InstanceCheck } from "../tauri/desktop-adapter";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import ConnectScreen from "./ConnectScreen.svelte";
import { ConnectController } from "./connect-controller.svelte";

function setup(instances: Record<string, InstanceCheck> = {}) {
  const controller = new ConnectController(new FakeDesktopAdapter({ instances }));
  render(ConnectScreen, { controller });
  return controller;
}

async function checkAddress(address: string) {
  await fireEvent.input(screen.getByLabelText(en.connect_url_label), { target: { value: address } });
  await fireEvent.click(screen.getByRole("button", { name: en.connect_check }));
  await screen.findByTestId("connect-message");
}

describe("ConnectScreen", () => {
  beforeEach(async () => {
    await locale.set("en");
  });

  it("keeps the sign-in form disabled until a check succeeds", async () => {
    setup();
    expect(screen.getByTestId("sign-in-form")).toBeDisabled();
    expect(screen.getByRole("button", { name: en.connect_check })).toBeDisabled();
    expect(screen.getByText(en.signin_check_first)).toBeInTheDocument();

    await checkAddress("paperless.example.com");

    expect(screen.getByText(en.connect_connected_builtin)).toBeInTheDocument();
    expect(screen.getByTestId("sign-in-form")).toBeEnabled();
    expect(screen.queryByText(en.signin_check_first)).not.toBeInTheDocument();
    expect(screen.queryByTestId("not-encrypted")).not.toBeInTheDocument();
  });

  it("shows Companion Mode and the not-encrypted note for a local http address", async () => {
    setup({
      "http://nas.local:3000": {
        kind: "connected",
        url: "http://nas.local:3000",
        archiveMode: "paperless",
        encrypted: false,
        version: "4.9.1",
      },
    });
    await checkAddress("http://nas.local:3000/");

    expect(screen.getByText(en.connect_connected_companion)).toBeInTheDocument();
    expect(screen.getByText("Paperless-AI 4.9.1 · http://nas.local:3000")).toBeInTheDocument();
    expect(screen.getByTestId("not-encrypted")).toHaveTextContent(en.connect_not_encrypted);
  });

  it.each<[InstanceCheck, string]>([
    [{ kind: "versionTooOld", found: "4.8.2" }, "Paperless-AI 4.9.0 or newer is required (found 4.8.2)"],
    [{ kind: "archiveNotSetUp" }, en.connect_archive_not_set_up],
    [{ kind: "httpRefused" }, en.connect_http_refused],
    [{ kind: "notFound" }, en.connect_not_found],
  ])("shows the message for %o and keeps sign-in disabled", async (answer, text) => {
    setup({ "https://nas.example": answer });
    await checkAddress("nas.example");

    expect(screen.getByTestId("connect-message")).toHaveTextContent(text);
    expect(screen.getByTestId("sign-in-form")).toBeDisabled();
  });

  it("disables sign-in again when the address changes", async () => {
    setup();
    await checkAddress("paperless.example.com");
    expect(screen.getByTestId("sign-in-form")).toBeEnabled();

    await fireEvent.input(screen.getByLabelText(en.connect_url_label), { target: { value: "paperless.example.org" } });

    expect(screen.getByTestId("sign-in-form")).toBeDisabled();
    expect(screen.queryByTestId("connect-message")).not.toBeInTheDocument();
  });

  it("speaks German", async () => {
    await locale.set("de");
    setup();
    await fireEvent.input(screen.getByLabelText(de.connect_url_label), { target: { value: "old.example" } });
    await fireEvent.click(screen.getByRole("button", { name: de.connect_check }));

    expect(await screen.findByTestId("connect-message")).toHaveTextContent(
      "Paperless-AI 4.9.0 oder neuer ist erforderlich (gefunden: 4.8.2)",
    );
    expect(screen.getByText(de.connect_title)).toBeInTheDocument();
  });
});
