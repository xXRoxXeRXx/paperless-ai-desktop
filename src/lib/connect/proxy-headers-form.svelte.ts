import type { EnteredProxyHeader, ProxyHeaderProblem } from "../tauri/desktop-adapter";

export interface ProxyHeaderRow {
  readonly id: number;
  name: string;
  value: string;
  /** The Account has this header already: only its name is known, and an empty value keeps the old one. */
  readonly stored: boolean;
}

/** The i18n key of the message for each problem; `{name}` is the header's name. */
export const PROXY_HEADER_PROBLEMS: Record<ProxyHeaderProblem, string> = {
  incomplete: "proxy_header_error_incomplete",
  invalidName: "proxy_header_error_invalid_name",
  reservedName: "proxy_header_error_reserved_name",
  duplicateName: "proxy_header_error_duplicate_name",
  invalidValue: "proxy_header_error_invalid_value",
};

/**
 * The Proxy Headers the user enters under "Advanced sign-in options". The backend checks them
 * together with the address, so every edit discards the last check (`onEdit`).
 */
export class ProxyHeadersForm {
  /** The options are unfolded. */
  open = $state(false);
  rows = $state<ProxyHeaderRow[]>([]);
  /** The row the backend refused, and why. */
  problem = $state.raw<{ rowId: number; kind: ProxyHeaderProblem } | null>(null);

  readonly #onEdit: () => void;
  #lastId = 0;

  constructor(onEdit: () => void) {
    this.#onEdit = onEdit;
  }

  /** What the backend gets, one entry per row. */
  get entered(): EnteredProxyHeader[] {
    return this.rows.map(({ name, value, stored }) => ({
      name,
      value: stored && value.trim() === "" ? null : value,
    }));
  }

  /** The user entered a value. */
  get hasValues(): boolean {
    return this.rows.some(({ value }) => value.trim() !== "");
  }

  /** Forgets everything entered. */
  reset(): void {
    this.open = false;
    this.setStored([]);
  }

  /** Starts with the headers the Account has, by name. */
  setStored(names: string[]): void {
    this.problem = null;
    this.rows = names.map((name) => this.#row(name, true));
  }

  add(): void {
    this.rows.push(this.#row("", false));
    this.#edited();
  }

  remove(id: number): void {
    this.rows = this.rows.filter((row) => row.id !== id);
    this.#edited();
  }

  edit(id: number, change: Partial<Pick<ProxyHeaderRow, "name" | "value">>): void {
    const row = this.rows.find((candidate) => candidate.id === id);
    if (!row) return;
    Object.assign(row, change);
    this.#edited();
  }

  /** The backend refused the row at `index` of `entered`. */
  refuse(index: number, kind: ProxyHeaderProblem): void {
    const row = this.rows[index];
    this.problem = row ? { rowId: row.id, kind } : null;
    this.open = true;
  }

  #row(name: string, stored: boolean): ProxyHeaderRow {
    return { id: ++this.#lastId, name, value: "", stored };
  }

  #edited(): void {
    this.problem = null;
    this.#onEdit();
  }
}
