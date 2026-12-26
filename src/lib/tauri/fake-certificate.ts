import type { CertificateInfo, CertificateProblem, ReadCertificate } from "./desktop-adapter";

/** What the fake file dialog answers. */
export const DEMO_CERTIFICATE_FILE = "C:\\Users\\Anna\\Documents\\laptop.p12";

/** The password the demo server's certificate opens with. */
export const DEMO_CERTIFICATE_PASSWORD = "demo";

const DAY = 24 * 60 * 60 * 1000;

const VALID: CertificateInfo = { subject: "Anna Laptop", expiresAt: Date.now() + 400 * DAY };
const EXPIRED: CertificateInfo = { subject: "Anna Laptop", expiresAt: Date.now() - 20 * DAY };
/** Of an authority the demo server does not know. */
const STRANGER: CertificateInfo = { subject: "Stranger", expiresAt: Date.now() + 400 * DAY };

/** The password decides what is in the fake file. */
export function readDemoCertificate(id: number, password: string): ReadCertificate {
  switch (password) {
    case DEMO_CERTIFICATE_PASSWORD:
      return { kind: "read", id, info: VALID };
    case "expired":
      return { kind: "read", id, info: EXPIRED };
    case "stranger":
      return { kind: "read", id, info: STRANGER };
    case "large":
      return { kind: "refused", problem: "tooLarge" };
    case "broken":
      return { kind: "refused", problem: "unreadable" };
    case "unsupported":
      return { kind: "refused", problem: "unsupported" };
    case "nokey":
      return { kind: "refused", problem: "noPrivateKey" };
    default:
      return { kind: "refused", problem: "wrongPassword" };
  }
}

/** A host containing `mtls` wants a Client Certificate; `null` when it lets `certificate` through. */
export function demoCertificateProblem(host: string, certificate: CertificateInfo | null): CertificateProblem | null {
  if (!host.includes("mtls")) return null;
  if (!certificate) return "missing";
  if (certificate.expiresAt <= Date.now()) return "expired";
  return certificate.subject === STRANGER.subject ? "refused" : null;
}
