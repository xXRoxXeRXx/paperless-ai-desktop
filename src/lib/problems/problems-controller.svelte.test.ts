import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it, onTestFinished, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import type { FailedSynchronization } from "../tauri/desktop-adapter";
import { DEMO_FAILED_SYNCHRONIZATIONS, DEMO_WATCHED_FOLDERS, FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import ProblemsSection from "./ProblemsSection.svelte";
import { formatFailedAt, locationOf, ProblemsController } from "./problems-controller.svelte";

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const demo = () =>
  new FakeDesktopAdapter({ failedSynchronizations: DEMO_FAILED_SYNCHRONIZATIONS, watchedFolders: DEMO_WATCHED_FOLDERS });

describe("ProblemsController", () => {
  it("loads every Failed Synchronization", async () => {
    const controller = new ProblemsController(demo());
    expect(controller.loaded).toBe(false);
    await controller.load();
    expect(controller.loaded).toBe(true);
    expect(controller.items.map((item) => item.fileName)).toEqual([
      "Mietvertrag-2026.docx",
      "2026-11-28_scan_0042.pdf",
    ]);
  });

  it("retries one file and tells the caller", async () => {
    const fake = demo();
    const onRetried = vi.fn();
    const controller = new ProblemsController(fake, onRetried);
    await controller.load();

    await controller.retry(101);

    expect(controller.items.map((item) => item.id)).toEqual([102]);
    expect((await fake.listFailedSynchronizations()).map((item) => item.id)).toEqual([102]);
    expect((await fake.listWatchedFolders())[0].counts).toMatchObject({ failed: 1, pending: 8 });
    expect(onRetried).toHaveBeenCalledOnce();
    expect(controller.retrying).toEqual([]);
  });

  it("retries all", async () => {
    const fake = demo();
    const retry = vi.spyOn(fake, "retryFailedSynchronizations");
    const controller = new ProblemsController(fake);
    await controller.load();

    await controller.retryAll();

    expect(retry).toHaveBeenCalledWith(undefined);
    expect(controller.items).toEqual([]);
    expect(controller.retryingAll).toBe(false);
  });

  it("forgets a failed Sent File, but no Local File of a Watched Folder", async () => {
    const sent = { ...DEMO_FAILED_SYNCHRONIZATIONS[0], id: 7, watchedFolderId: null };
    const fake = new FakeDesktopAdapter({ failedSynchronizations: [...DEMO_FAILED_SYNCHRONIZATIONS, sent] });
    const controller = new ProblemsController(fake);
    await controller.load();

    await controller.forget(controller.items[0]);
    expect(controller.items.map((item) => item.id)).toEqual([101, 102, 7]);

    fake.failNext("forgetSentFile");
    await controller.forget(sent);
    expect(controller.error).toEqual({ kind: "forgetFailed" });
    expect(controller.items).toHaveLength(3);

    await controller.forget(sent);
    expect(controller.error).toBeNull();
    expect(controller.items.map((item) => item.id)).toEqual([101, 102]);
  });

  it("keeps the list and reports when retrying fails", async () => {
    const fake = demo();
    fake.failAlways("retryFailedSynchronizations", new Error("db locked"));
    const onRetried = vi.fn();
    const controller = new ProblemsController(fake, onRetried);
    await controller.load();

    await controller.retry(101);

    expect(controller.error).toEqual({ kind: "retryFailed" });
    expect(controller.items).toHaveLength(2);
    expect(onRetried).not.toHaveBeenCalled();
  });

  it("reveals a file and reports a missing one", async () => {
    const fake = new FakeDesktopAdapter({
      failedSynchronizations: DEMO_FAILED_SYNCHRONIZATIONS,
      watchedFolders: DEMO_WATCHED_FOLDERS,
      missingFiles: [102],
    });
    const reveal = vi.spyOn(fake, "revealLocalFile");
    const controller = new ProblemsController(fake);
    await controller.load();

    await controller.reveal(controller.items[0]);
    expect(reveal).toHaveBeenLastCalledWith(101);
    expect(controller.error).toBeNull();

    await controller.reveal(controller.items[1]);
    expect(controller.error).toEqual({ kind: "revealNotFound", fileName: "2026-11-28_scan_0042.pdf" });

    fake.setFileManagerFailure("no file manager");
    await controller.reveal(controller.items[0]);
    expect(controller.error).toEqual({
      kind: "revealFailed",
      fileName: "Mietvertrag-2026.docx",
      message: "no file manager",
    });
  });

  it("reports a list that cannot be loaded", async () => {
    const fake = demo();
    fake.failAlways("listFailedSynchronizations", new Error("db"));
    const controller = new ProblemsController(fake);
    await controller.load();
    expect(controller.error).toEqual({ kind: "loadFailed" });
    expect(controller.loaded).toBe(true);
  });

  it("reloads when the overall state changes, until stopped", async () => {
    const fake = demo();
    const controller = new ProblemsController(fake);
    const stop = controller.watch();
    await controller.load();
    await tick();
    // The run retried them and nothing failed again.
    await fake.retryFailedSynchronizations();
    fake.setSyncStatus("synchronizing");
    await tick();
    expect(controller.items).toEqual([]);

    stop();
    fake.recordFailedSynchronizations(DEMO_FAILED_SYNCHRONIZATIONS);
    fake.setSyncStatus("synchronized");
    await tick();
    expect(controller.items).toEqual([]);
  });
});

describe("ProblemsController after a scan", () => {
  it("drops the files the scan forgot, although the overall state stays the same", async () => {
    const fake = demo();
    const controller = new ProblemsController(fake);
    onTestFinished(controller.watch());
    await controller.load();
    const [gone, ...left] = controller.items.map((item) => item.id);
    fake.forgetFailedSynchronizations([gone]);
    await tick();
    expect(controller.items.map((item) => item.id)).toEqual(left);
  });
});

describe("helpers", () => {
  it("joins the sub-folder of a file to its Watched Folder", () => {
    const item = DEMO_FAILED_SYNCHRONIZATIONS[0];
    expect(locationOf(item)).toBe("/home/anna/Documents/Paperless/Verträge");
    expect(locationOf({ ...item, folderPath: "C:\\Scans\\", relativePath: "2026/11/a.pdf" })).toBe("C:\\Scans\\2026\\11");
    expect(locationOf({ ...item, folderPath: "/", relativePath: "a.pdf" })).toBe("/");
  });

  it("formats the time in the user's language", () => {
    const time = Date.UTC(2026, 11, 4, 9, 12);
    expect(formatFailedAt(time, "en")).toMatch(/Dec 4, 2026/);
    expect(formatFailedAt(time, "de")).toMatch(/04\.12\.2026/);
  });
});

/** The section only shows the list; the Account's session loads it. */
function loading(controller: ProblemsController): ProblemsController {
  void controller.load();
  return controller;
}

describe("ProblemsSection", () => {
  it("lists file name, Watched Folder, reason and time", async () => {
    await locale.set("en");
    render(ProblemsSection, { controller: loading(new ProblemsController(demo())) });
    const rows = await screen.findAllByTestId("failed-synchronization");
    expect(rows).toHaveLength(2);
    expect(within(rows[0]).getByTestId("failed-file-name")).toHaveTextContent("Mietvertrag-2026.docx");
    expect(within(rows[0]).getByTestId("failed-folder")).toHaveTextContent("/home/anna/Documents/Paperless/Verträge");
    expect(within(rows[0]).getByTestId("failed-reason")).toHaveTextContent("password-protected");
    expect(within(rows[0]).getByTestId("failed-at")).toHaveAttribute("datetime", "2026-12-04T09:12:00.000Z");
    expect(within(rows[1]).getByTestId("failed-reason")).toHaveTextContent(en.failure_no_outcome);
    expect(screen.getByTestId("problems-count")).toHaveTextContent("2");
  });

  it("translates the app's reasons and shows the Instance's messages and details as they are", async () => {
    const failed = (id: number, reason: FailedSynchronization["reason"]): FailedSynchronization => ({
      ...DEMO_FAILED_SYNCHRONIZATIONS[0],
      id,
      reason,
    });
    const items = [
      failed(1, { code: "noOutcome", detail: null }),
      failed(2, { code: "unreadable", detail: "Access is denied. (os error 5)" }),
      failed(3, { code: null, detail: "Encrypted PDF" }),
      failed(4, null),
    ];
    for (const [lang, messages] of [
      ["en", en],
      ["de", de],
    ] as const) {
      await locale.set(lang);
      const { unmount } = render(ProblemsSection, {
        controller: loading(new ProblemsController(new FakeDesktopAdapter({ failedSynchronizations: items }))),
      });
      const rows = await screen.findAllByTestId("failed-synchronization");
      const reasons = rows.map((row) => within(row).getByTestId("failed-reason"));
      expect(reasons[0]).toHaveTextContent(messages.failure_no_outcome);
      expect(reasons[1]).toHaveTextContent(messages.failure_unreadable);
      expect(within(reasons[1]).getByTestId("failure-detail")).toHaveTextContent("Access is denied. (os error 5)");
      expect(reasons[2]).toHaveTextContent("Encrypted PDF");
      expect(within(reasons[2]).queryByTestId("failure-detail")).not.toBeInTheDocument();
      expect(reasons[3]).toHaveTextContent(messages.problems_no_reason);
      unmount();
    }
    await locale.set("en");
  });

  it("is hidden when nothing failed", async () => {
    await locale.set("en");
    const controller = loading(new ProblemsController(new FakeDesktopAdapter()));
    render(ProblemsSection, { controller });
    await tick();
    expect(controller.loaded).toBe(true);
    expect(screen.queryByTestId("problems")).not.toBeInTheDocument();
  });

  it("retries one, then the section disappears after Retry all", async () => {
    await locale.set("en");
    const fake = demo();
    const controller = loading(new ProblemsController(fake));
    onTestFinished(controller.watch());
    render(ProblemsSection, { controller });
    await fireEvent.click(await screen.findByRole("button", { name: "Retry Mietvertrag-2026.docx" }));
    expect(await screen.findAllByTestId("failed-synchronization")).toHaveLength(1);
    // One left: no "Retry all".
    expect(screen.queryByRole("button", { name: en.problems_retry_all })).not.toBeInTheDocument();

    fake.recordFailedSynchronizations(DEMO_FAILED_SYNCHRONIZATIONS);
    // A run ended (the overall state changed): the list is read again.
    fake.setSyncStatus("synchronizing");
    await fireEvent.click(await screen.findByRole("button", { name: en.problems_retry_all }));
    await vi.waitFor(() => expect(screen.queryByTestId("problems")).not.toBeInTheDocument());
    expect(await fake.listFailedSynchronizations()).toEqual([]);
  });

  it("shows a file in its folder and explains a missing one, in German", async () => {
    await locale.set("de");
    const fake = new FakeDesktopAdapter({
      failedSynchronizations: DEMO_FAILED_SYNCHRONIZATIONS,
      watchedFolders: DEMO_WATCHED_FOLDERS,
      missingFiles: [102],
    });
    const reveal = vi.spyOn(fake, "revealLocalFile");
    render(ProblemsSection, { controller: loading(new ProblemsController(fake)) });
    expect(await screen.findByRole("heading", { name: new RegExp(de.problems_title) })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Mietvertrag-2026.docx im Ordner zeigen" }));
    expect(reveal).toHaveBeenCalledWith(101);

    await fireEvent.click(screen.getByRole("button", { name: "2026-11-28_scan_0042.pdf im Ordner zeigen" }));
    expect(await screen.findByTestId("problems-error")).toHaveTextContent(
      "2026-11-28_scan_0042.pdf und sein Ordner existieren nicht mehr.",
    );
    await fireEvent.click(screen.getByRole("button", { name: de.problems_dismiss }));
    expect(screen.queryByTestId("problems-error")).not.toBeInTheDocument();
  });
});
