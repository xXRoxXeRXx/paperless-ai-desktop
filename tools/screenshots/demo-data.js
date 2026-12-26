// Runs in the page before the app starts and gives Account 1 of the fake the data the screenshots show.
// `?problems=none` leaves out the failed Synchronization (for the banner).
(() => {
  const DOCS = "C:\\Users\\Anna\\Documents\\Paperless";
  const SCAN = "D:\\Scanner";
  const at = (day, hour, minute) => Date.UTC(2026, 11, day, hour, minute);
  const locked = { code: null, detail: "The file is password-protected and cannot be read." };
  const folder = (id, path, tag, exclusionPatterns = []) => ({
    id, path, exclusionPatterns, tag, tagRefused: false, available: true,
  });
  // Relative paths use "/", as in the backend.
  const entry = (id, occurredAt, kind, folderPath, relativePath, documentId, reason = null) => ({
    id, occurredAt, kind, folderPath, relativePath, documentId, duplicateCopyDocumentId: null, reason,
  });

  function fill(fake) {
    fake.state.latencyMs = 0;
    const query = new URLSearchParams(location.search);
    if (query.get("accounts") === "none") return;
    const account = fake.forAccount(1).state;
    account.watchedFolders = [folder(1, DOCS, "Paperless Desktop", ["**/tmp/**"]), folder(2, SCAN, "Scanner")];
    account.failedSynchronizations = query.get("problems") === "none" ? [] : [{
      id: 1, watchedFolderId: 1, folderPath: DOCS, relativePath: "Contracts/Lease-2026.pdf",
      fileName: "Lease-2026.pdf", reason: locked, failedAt: at(22, 9, 12),
    }];
    account.activity = [
      entry(6, at(22, 9, 14), "uploaded", DOCS, "Invoices/2026-12-22_Electricity.pdf", 1287),
      entry(5, at(22, 9, 12), "failed", DOCS, "Contracts/Lease-2026.pdf", null, locked),
      entry(4, at(22, 8, 55), "versionUploaded", DOCS, "Contracts/Car-Insurance.pdf", 1102),
      entry(3, at(21, 18, 2), "duplicate", SCAN, "2026-12-21_scan_0041.pdf", 1250),
      entry(2, at(21, 17, 40), "uploaded", SCAN, "2026-12-21_scan_0040.pdf", 1249),
      entry(1, at(21, 17, 38), "uploaded", SCAN, "2026-12-21_scan_0039.pdf", 1248),
    ];
    // The signed-out Account.
    fake.removeAccount(4);
  }

  let fake;
  Object.defineProperty(window, "__desktopFake", {
    configurable: true,
    get: () => fake,
    set(value) {
      fake = value;
      fill(value);
    },
  });
})();
