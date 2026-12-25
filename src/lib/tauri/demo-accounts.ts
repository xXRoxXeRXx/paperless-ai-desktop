import type { FakeAccountState } from "./fake-account";
import { DEMO_ACTIVITY, DEMO_FAILED_SYNCHRONIZATIONS, DEMO_WATCHED_FOLDERS } from "./fake-desktop-adapter";

/**
 * The Accounts the browser demo starts with, in the order they were added. The users and addresses
 * are those of the fake's sign-in, so signing out and in again continues the same Account.
 */
export const DEMO_ACCOUNTS: Partial<FakeAccountState>[] = [
  // Failed Synchronizations, a folder that is not available, and every kind of Activity.
  {
    account: {
      id: 1,
      kind: "paperlessAi",
      instanceUrl: "https://paperless.example.com",
      userId: "1",
      displayName: "Anna",
      name: "Private",
    },
    signedIn: true,
    instanceKind: "paperlessAi",
    archiveMode: "builtin",
    instanceVersion: "4.9.0",
    watchedFolders: DEMO_WATCHED_FOLDERS,
    failedSynchronizations: DEMO_FAILED_SYNCHRONIZATIONS,
    activity: DEMO_ACTIVITY,
  },
  // Everything synchronized.
  {
    account: {
      id: 2,
      kind: "paperlessNgx",
      instanceUrl: "https://ngx.example.com",
      userId: "3",
      displayName: "Anna Muster",
      name: "Company",
    },
    signedIn: true,
    instanceKind: "paperlessNgx",
    instanceVersion: "3.5.1",
    tikaEnabled: true,
    watchedFolders: [
      {
        id: 1,
        path: "/home/anna/Company",
        exclusionPatterns: [],
        tag: "Company",
        tagRefused: false,
        counts: { synchronized: 412, duplicate: 9, failed: 0, pending: 0 },
        available: true,
      },
    ],
    activity: [
      {
        id: 1,
        occurredAt: Date.UTC(2026, 11, 4, 7, 30),
        kind: "duplicate",
        folderPath: "/home/anna/Company",
        relativePath: "Invoices/2026-1204.pdf",
        documentId: 88,
        duplicateCopyDocumentId: 91,
        reason: null,
      },
    ],
  },
  // Paused.
  {
    account: {
      id: 3,
      kind: "paperlessAi",
      instanceUrl: "https://club.example.org",
      userId: "2",
      displayName: "bob",
      name: "Club",
    },
    signedIn: true,
    instanceKind: "paperlessAi",
    archiveMode: "builtin",
    instanceVersion: "4.9.0",
    syncPaused: true,
    syncStatus: "paused",
    watchedFolders: [
      {
        id: 1,
        path: "/home/anna/Club",
        exclusionPatterns: [],
        tag: null,
        tagRefused: false,
        counts: { synchronized: 18, duplicate: 0, failed: 0, pending: 5 },
        available: true,
      },
    ],
  },
  // Signed out; its Watched Folders stay.
  {
    account: {
      id: 4,
      kind: "paperlessNgx",
      instanceUrl: "https://ngx2.example.com",
      userId: "4",
      displayName: "bob",
      name: "Archive",
    },
    signedIn: false,
    instanceKind: "paperlessNgx",
    instanceVersion: "2.16.3",
    watchedFolders: [
      {
        id: 1,
        path: "/home/anna/Archive",
        exclusionPatterns: [],
        tag: "Paperless Desktop",
        tagRefused: true,
        counts: { synchronized: 64, duplicate: 1, failed: 0, pending: 0 },
        available: true,
      },
    ],
  },
];

/** The demo Accounts for the page's query: `?accounts=none`, `?accounts=one`, otherwise all. */
export function demoAccounts(search = ""): Partial<FakeAccountState>[] {
  switch (new URLSearchParams(search).get("accounts")) {
    case "none":
      return [];
    case "one":
      return DEMO_ACCOUNTS.slice(0, 1);
    default:
      return DEMO_ACCOUNTS;
  }
}
