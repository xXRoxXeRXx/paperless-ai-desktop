import type { FailureCode, FailureReason } from "../tauri/desktop-adapter";

/** The i18n key of each reason the app gives itself. */
const FAILURE_KEYS: Record<FailureCode, string> = {
  rejected: "failure_rejected",
  storeFailed: "failure_store_failed",
  noOutcome: "failure_no_outcome",
  taskRevoked: "failure_task_revoked",
  consumeFailed: "failure_consume_failed",
  unreadable: "failure_unreadable",
  missing: "failure_missing",
  lookupFailed: "failure_lookup_failed",
  offline: "failure_offline",
  forbidden: "failure_forbidden",
  notSupported: "failure_not_supported",
  hostNotAllowed: "failure_host_not_allowed",
  versionTooOld: "failure_version_too_old",
  unexpected: "failure_unexpected",
};

/** How a reason is shown: a translated text (`key`) or the Instance's message (`text`), and a detail line. */
export type ReasonView = { key: string; text?: never; detail: string | null } | { text: string; key?: never; detail: null };

/**
 * The app's code becomes its translated text, with the technical detail below it; a reason
 * without a code is the Instance's message (or what an earlier version stored), shown as it is.
 * `null` when there is nothing to show.
 */
export function reasonView(reason: FailureReason | null): ReasonView | null {
  if (!reason) return null;
  const detail = reason.detail?.trim() || null;
  if (reason.code) return { key: FAILURE_KEYS[reason.code] ?? "failure_unexpected", detail };
  return detail ? { text: detail, detail: null } : null;
}
