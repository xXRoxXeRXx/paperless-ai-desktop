import type { AccountPort, CertificateFileProblem, CertificateInfo, EnteredCertificate } from "../tauri/desktop-adapter";

/** The desktop adapter ports ClientCertificateForm uses. */
export type ClientCertificatePorts = Pick<AccountPort, "pickClientCertificateFile" | "readClientCertificate" | "forgetClientCertificates">;

/** The i18n key of the message for each problem with the chosen file. */
export const CERTIFICATE_FILE_PROBLEMS: Record<CertificateFileProblem, string> = {
  tooLarge: "client_certificate_error_too_large",
  unreadable: "client_certificate_error_unreadable",
  unsupported: "client_certificate_error_unsupported",
  wrongPassword: "client_certificate_error_wrong_password",
  noPrivateKey: "client_certificate_error_no_private_key",
};

/** Until when a certificate is valid: an i18n key, its date and whether that is over. */
export function certificateValidity({ expiresAt }: CertificateInfo, locale: string, now = Date.now()) {
  const expired = expiresAt <= now;
  const date = new Intl.DateTimeFormat(locale, { dateStyle: "medium" }).format(new Date(expiresAt));
  return { key: expired ? "client_certificate_expired" : "client_certificate_valid_until", values: { date }, expired };
}

/**
 * The Client Certificate the user chooses under "Advanced sign-in options". The backend reads the
 * file and keeps the certificate; the window knows only its subject and expiry. Every change of
 * the certificate or the chosen file discards the last check of the address (`onEdit`).
 */
export class ClientCertificateForm {
  /** The certificate in use; `id` is `null` for the one stored for the Account. */
  certificate = $state.raw<{ id: number | null; info: CertificateInfo } | null>(null);
  /** A chosen file that still needs its password. It replaces `certificate` once it is read. */
  file = $state.raw<{ path: string; name: string } | null>(null);
  password = $state("");
  problem = $state.raw<CertificateFileProblem | null>(null);
  reading = $state(false);

  readonly #ports: ClientCertificatePorts;
  readonly #onEdit: () => void;
  /** Bumped when the file changes; an answer about an older one is ignored. */
  #request = 0;

  constructor(ports: ClientCertificatePorts, onEdit: () => void) {
    this.#ports = ports;
    this.#onEdit = onEdit;
  }

  /** What the backend gets. */
  get entered(): EnteredCertificate {
    if (!this.certificate) return { kind: "none" };
    const { id } = this.certificate;
    return id === null ? { kind: "stored" } : { kind: "checked", id };
  }

  /** The user chose a certificate or a file, rather than keeping the stored certificate. */
  get isNew(): boolean {
    return this.file !== null || (this.certificate !== null && this.certificate.id !== null);
  }

  /** Forgets everything chosen, also in the backend. */
  reset(): void {
    this.setStored(null);
    // Without an answer the backend still forgets them after the next sign-in.
    this.#ports.forgetClientCertificates().catch(() => {});
  }

  /** Starts with the certificate the Account has. */
  setStored(info: CertificateInfo | null): void {
    this.#setFile(null);
    this.certificate = info && { id: null, info };
  }

  /** Lets the user choose a file. `title` is the title of the file dialog. */
  async choose(title: string): Promise<void> {
    const request = this.#request;
    let path: string | null;
    try {
      path = await this.#ports.pickClientCertificateFile(title);
    } catch {
      return;
    }
    if (path === null || request !== this.#request) return;
    this.#setFile({ path, name: path.split(/[\\/]/).at(-1) || path });
    this.#onEdit();
  }

  setPassword(value: string): void {
    this.password = value;
    this.problem = null;
  }

  /** The user confirms the password: `read`, and the last check of the address no longer counts. */
  async use(): Promise<boolean> {
    const used = await this.read();
    if (used) this.#onEdit();
    return used;
  }

  /** Reads the chosen file with the password. Answers whether its certificate is in use now. */
  async read(): Promise<boolean> {
    if (!this.file || this.reading) return false;
    const request = this.#request;
    this.reading = true;
    this.problem = null;
    let problem: CertificateFileProblem = "unreadable";
    try {
      const read = await this.#ports.readClientCertificate(this.file.path, this.password, this.certificate?.id ?? null);
      if (request !== this.#request) return false;
      if (read.kind === "read") {
        this.#setFile(null);
        this.certificate = { id: read.id, info: read.info };
        return true;
      }
      problem = read.problem;
    } catch {
      if (request !== this.#request) return false;
    }
    this.reading = false;
    this.problem = problem;
    return false;
  }

  /** Leaves the chosen file aside; the certificate in use stays. */
  discardFile(): void {
    this.#setFile(null);
    this.#onEdit();
  }

  remove(): void {
    this.certificate = null;
    this.#onEdit();
  }

  #setFile(file: { path: string; name: string } | null): void {
    this.#request += 1;
    this.file = file;
    this.password = "";
    this.problem = null;
    this.reading = false;
  }
}
