import { describe, expect, it } from "vitest";
import de from "#lib/i18n/de.json";
import en from "#lib/i18n/en.json";
import type { FailureCode } from "../tauri/desktop-adapter";
import { reasonView } from "./failure-reason";

const CODES: FailureCode[] = [
  "rejected",
  "storeFailed",
  "noOutcome",
  "taskRevoked",
  "consumeFailed",
  "unreadable",
  "lookupFailed",
  "offline",
  "forbidden",
  "notSupported",
  "hostNotAllowed",
  "versionTooOld",
  "unexpected",
];

describe("reasonView", () => {
  it("has a text in both languages for every code", () => {
    for (const code of CODES) {
      const view = reasonView({ code, detail: null });
      const key = view?.key as keyof typeof en;
      expect(en[key], code).toBeTruthy();
      expect(de[key], code).toBeTruthy();
      expect(de[key], code).not.toBe(en[key]);
    }
  });

  it("keeps the detail of a code and the Instance's message as they are", () => {
    expect(reasonView({ code: "unreadable", detail: " os error 5 " })).toEqual({
      key: "failure_unreadable",
      detail: "os error 5",
    });
    expect(reasonView({ code: "rejected", detail: "  " })).toEqual({ key: "failure_rejected", detail: null });
    expect(reasonView({ code: null, detail: "Encrypted PDF" })).toEqual({ text: "Encrypted PDF", detail: null });
  });

  it("shows nothing without a reason", () => {
    expect(reasonView(null)).toBeNull();
    expect(reasonView({ code: null, detail: null })).toBeNull();
    expect(reasonView({ code: null, detail: " " })).toBeNull();
  });
});
