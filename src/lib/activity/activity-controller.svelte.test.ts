import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it, vi } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import type { ActivityEntry, InstanceKind } from "../tauri/desktop-adapter";
import { DEMO_ACTIVITY, FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import ActivitySection from "./ActivitySection.svelte";
import { ActivityController, fileNameOf, formatOccurredAt, locationOf, PAGE_SIZE } from "./activity-controller.svelte";

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const demo = () => new FakeDesktopAdapter({ activity: DEMO_ACTIVITY });

function entry(id: number, overrides: Partial<ActivityEntry> = {}): ActivityEntry {
  return {
    id,
    occurredAt: Date.UTC(2026, 11, 4, 9, 0) + id * 60_000,
    kind: "uploaded",
    folderPath: "/scans",
    relativePath: `file-${id}.pdf`,
    documentId: id,
    reason: null,
    ...overrides,
  };
}

/** The ids of the Documents opened in the browser, in order. */
function spyOnOpenedDocuments(fake: FakeDesktopAdapter) {
  const openDocument = vi.spyOn(fake, "openDocument");
  return () => openDocument.mock.calls.map(([documentId]) => documentId);
}

/** `count` entries, newest (highest id) first, as the backend lists them. */
const many = (count: number) => Array.from({ length: count }, (_, index) => entry(count - index));

describe("ActivityController", () => {
  it("loads the log newest first, as the backend gives it", async () => {
    const controller = new ActivityController(demo());
    expect(controller.loaded).toBe(false);
    await controller.load();
    expect(controller.loaded).toBe(true);
    expect(controller.items.map((item) => item.id)).toEqual([6, 5, 4, 3, 2, 1]);
  });

  it("shows a page at a time", async () => {
    const controller = new ActivityController(new FakeDesktopAdapter({ activity: many(45) }));
    await controller.load();
    expect(controller.visible).toHaveLength(PAGE_SIZE);
    expect(controller.visible[0].id).toBe(45);
    expect(controller.hasMore).toBe(true);
    controller.showMore();
    controller.showMore();
    expect(controller.visible).toHaveLength(45);
    expect(controller.hasMore).toBe(false);
  });

  it("opens the Document of an entry and ignores entries without one", async () => {
    const fake = demo();
    const openedDocuments = spyOnOpenedDocuments(fake);
    const controller = new ActivityController(fake);
    await controller.load();
    await controller.open(controller.items[0]);
    await controller.open(controller.items.find((item) => item.documentId === null)!);
    expect(openedDocuments()).toEqual([1287]);
    expect(controller.error).toBeNull();
  });

  it("opens the Duplicate Copy of an entry and ignores entries without one", async () => {
    const fake = demo();
    const openedDocuments = spyOnOpenedDocuments(fake);
    const controller = new ActivityController(fake);
    await controller.load();
    await controller.openCopy(controller.items.find((item) => item.kind === "duplicate")!);
    await controller.openCopy(controller.items[0]);
    expect(openedDocuments()).toEqual([1251]);
  });

  it("reports when the browser cannot be opened", async () => {
    const fake = demo();
    fake.failAlways("openDocument", "no browser");
    const controller = new ActivityController(fake);
    await controller.load();
    await controller.open(controller.items[0]);
    expect(controller.error).toEqual({ kind: "openFailed", message: "no browser" });
    controller.dismissError();
    expect(controller.error).toBeNull();
  });

  it("reports a failed load and recovers on the next one", async () => {
    const fake = demo();
    fake.failNext("listActivity", new Error("db locked"));
    const controller = new ActivityController(fake);
    await controller.load();
    expect(controller.error).toEqual({ kind: "loadFailed" });
    await controller.load();
    expect(controller.error).toBeNull();
    expect(controller.items).toHaveLength(DEMO_ACTIVITY.length);
  });

  it("reloads when a file finishes and when the state changes, until stopped", async () => {
    const fake = new FakeDesktopAdapter();
    const list = vi.spyOn(fake, "listActivity");
    const controller = new ActivityController(fake);
    const stop = controller.watch();
    await tick();

    fake.recordActivity(entry(1));
    // The first file starts: nothing finished yet.
    fake.emitSyncProgress({ currentFile: "a.pdf", done: 0, total: 2, doneBytes: 0, totalBytes: 2000, bytesPerSecond: 0 });
    await tick();
    expect(list).not.toHaveBeenCalled();

    fake.emitSyncProgress({ currentFile: "b.pdf", done: 1, total: 2, doneBytes: 1000, totalBytes: 2000, bytesPerSecond: 0 });
    await tick();
    expect(controller.items.map((item) => item.id)).toEqual([1]);

    fake.recordActivity(entry(2));
    fake.setSyncStatus("offline");
    await tick();
    expect(controller.items.map((item) => item.id)).toEqual([2, 1]);
    const calls = list.mock.calls.length;

    stop();
    fake.setSyncStatus("synchronized");
    fake.emitSyncProgress({ currentFile: null, done: 2, total: 2, doneBytes: 2000, totalBytes: 2000, bytesPerSecond: 0 });
    await tick();
    expect(list).toHaveBeenCalledTimes(calls);
  });

  it("asks once more instead of twice in parallel while a load runs", async () => {
    const fake = new FakeDesktopAdapter({ activity: [entry(1)], latencyMs: 5 });
    const list = vi.spyOn(fake, "listActivity");
    const controller = new ActivityController(fake);
    const first = controller.load();
    void controller.load();
    void controller.load();
    expect(list).toHaveBeenCalledTimes(1);
    await first;
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(list).toHaveBeenCalledTimes(2);
  });
});

describe("activity helpers", () => {
  it("names the file and its folder", () => {
    expect(fileNameOf(entry(1, { relativePath: "2026/Rechnungen/a.pdf" }))).toBe("a.pdf");
    expect(locationOf(entry(1, { folderPath: "C:\\Scans", relativePath: "2026/a.pdf" }))).toBe("C:\\Scans\\2026");
    expect(locationOf(entry(1, { folderPath: "/scans", relativePath: "a.pdf" }))).toBe("/scans");
  });

  it("shows only the time for today", () => {
    const now = new Date(2026, 11, 4, 18, 0);
    const today = new Date(2026, 11, 4, 9, 5).getTime();
    const earlier = new Date(2026, 11, 3, 9, 5).getTime();
    expect(formatOccurredAt(today, "en-GB", now)).toBe("09:05");
    expect(formatOccurredAt(earlier, "de", now)).toBe("03.12.2026, 09:05");
  });
});

describe("ActivitySection", () => {
  async function renderWith(fake: FakeDesktopAdapter, instanceKind: InstanceKind = "paperlessAi") {
    const controller = new ActivityController(fake);
    render(ActivitySection, { controller, instanceKind });
    await tick();
    return controller;
  }

  it("lists every kind with a link only where there is a Document", async () => {
    await locale.set("en");
    const fake = demo();
    const openedDocuments = spyOnOpenedDocuments(fake);
    await renderWith(fake);

    expect(screen.getByRole("heading", { name: en.activity_title })).toBeInTheDocument();
    const rows = await screen.findAllByTestId("activity-entry");
    expect(rows.map((row) => row.dataset.kind)).toEqual([
      "uploaded",
      "failed",
      "versionUploaded",
      "duplicate",
      "uploaded",
      "uploaded",
    ]);
    expect(within(rows[0]).getByTestId("activity-kind")).toHaveTextContent(en.activity_kind_uploaded);
    expect(within(rows[1]).getByTestId("activity-kind")).toHaveTextContent(en.activity_kind_failed);
    expect(within(rows[1]).getByTestId("activity-reason")).toHaveTextContent("password-protected");
    expect(within(rows[2]).getByTestId("activity-kind")).toHaveTextContent(en.activity_kind_version_uploaded);
    expect(within(rows[3]).getByTestId("activity-kind")).toHaveTextContent(en.activity_kind_duplicate);
    // Failed entries have no link.
    expect(within(rows[1]).queryByTestId("activity-open")).not.toBeInTheDocument();
    expect(screen.getAllByTestId("activity-open")).toHaveLength(5);

    await fireEvent.click(within(rows[2]).getByRole("button", { name: "Open Kaufvertrag-Auto.pdf in Paperless-AI" }));
    expect(openedDocuments()).toEqual([1102]);
    // A Duplicate Copy exists only on Paperless-ngx; nothing about it for Paperless-AI.
    expect(screen.queryByTestId("activity-duplicate-copy")).not.toBeInTheDocument();
    expect(screen.queryByText(en.activity_open_ngx)).not.toBeInTheDocument();
  });

  it("opens Documents in Paperless-ngx and points out the Duplicate Copy it kept", async () => {
    await locale.set("en");
    const fake = demo();
    const openedDocuments = spyOnOpenedDocuments(fake);
    await renderWith(fake, "paperlessNgx");

    const rows = await screen.findAllByTestId("activity-entry");
    expect(within(rows[0]).getByTestId("activity-open")).toHaveTextContent(en.activity_open_ngx);
    expect(screen.queryByText(en.activity_open)).not.toBeInTheDocument();
    await fireEvent.click(within(rows[2]).getByRole("button", { name: "Open Kaufvertrag-Auto.pdf in Paperless-ngx" }));
    expect(openedDocuments()).toEqual([1102]);

    const copies = screen.getAllByTestId("activity-duplicate-copy");
    expect(copies).toHaveLength(1);
    expect(within(rows[3]).getByTestId("activity-duplicate-copy")).toHaveTextContent(
      "Paperless-ngx kept a copy (#1251). Set PAPERLESS_CONSUMER_DELETE_DUPLICATES=true to stop this.",
    );
    await fireEvent.click(within(rows[3]).getByRole("button", { name: "Open copy #1251" }));
    expect(openedDocuments()).toEqual([1102, 1251]);
    // The Duplicate's own link still opens the existing Document.
    await fireEvent.click(within(rows[3]).getByTestId("activity-open"));
    expect(openedDocuments()).toEqual([1102, 1251, 1250]);
  });

  it("names the Duplicate Copy in German", async () => {
    await locale.set("de");
    await renderWith(new FakeDesktopAdapter({ activity: [entry(9, { kind: "duplicate", duplicateCopyDocumentId: 12 })] }), "paperlessNgx");
    expect(await screen.findByTestId("activity-duplicate-copy")).toHaveTextContent(
      "Paperless-ngx hat eine Kopie behalten (#12). Setze PAPERLESS_CONSUMER_DELETE_DUPLICATES=true, um das zu verhindern.",
    );
    expect(screen.getByRole("button", { name: "Kopie #12 öffnen" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "file-9.pdf in Paperless-ngx öffnen" })).toBeInTheDocument();
  });

  it("translates the app's reasons of failed entries", async () => {
    await locale.set("de");
    await renderWith(
      new FakeDesktopAdapter({
        activity: [entry(1, { kind: "failed", reason: { code: "lookupFailed", detail: "timed out" } })],
      }),
    );
    const reason = await screen.findByTestId("activity-reason");
    expect(reason).toHaveTextContent(de.failure_lookup_failed);
    expect(within(reason).getByTestId("failure-detail")).toHaveTextContent("timed out");
  });

  it("shows the empty state in German", async () => {
    await locale.set("de");
    await renderWith(new FakeDesktopAdapter());
    expect(screen.getByRole("heading", { name: de.activity_title })).toBeInTheDocument();
    expect(await screen.findByTestId("activity-empty")).toHaveTextContent(de.activity_empty);
  });

  it("shows more on request", async () => {
    await locale.set("en");
    await renderWith(new FakeDesktopAdapter({ activity: many(25) }));
    expect(await screen.findAllByTestId("activity-entry")).toHaveLength(PAGE_SIZE);
    expect(screen.getByTestId("activity-showing")).toHaveTextContent("20 of 25");
    await fireEvent.click(screen.getByRole("button", { name: en.activity_show_more }));
    expect(screen.getAllByTestId("activity-entry")).toHaveLength(25);
    expect(screen.queryByRole("button", { name: en.activity_show_more })).not.toBeInTheDocument();
  });

  it("shows an error when the browser cannot be opened, and dismisses it", async () => {
    await locale.set("de");
    const fake = demo();
    fake.failAlways("openDocument", "kein Browser");
    await renderWith(fake);
    await fireEvent.click((await screen.findAllByRole("button", { name: /in Paperless-AI öffnen/ }))[0]);
    expect(await screen.findByTestId("activity-error")).toHaveTextContent(
      "Das Dokument konnte nicht im Browser geöffnet werden: kein Browser",
    );
    await fireEvent.click(screen.getByRole("button", { name: de.activity_dismiss }));
    expect(screen.queryByTestId("activity-error")).not.toBeInTheDocument();
  });
});
