import type { EnteredOptions, StoredOptions } from "../tauri/desktop-adapter";
import { ClientCertificateForm, type ClientCertificatePorts } from "./client-certificate-form.svelte";
import { ProxyHeadersForm } from "./proxy-headers-form.svelte";

/** What the user enters under "Advanced sign-in options". `onEdit` hears every change. */
export class AdvancedOptions {
  /** The options are unfolded. */
  open = $state(false);
  readonly headers: ProxyHeadersForm;
  readonly certificate: ClientCertificateForm;

  constructor(ports: ClientCertificatePorts, onEdit: () => void) {
    this.headers = new ProxyHeadersForm(onEdit);
    this.certificate = new ClientCertificateForm(ports, onEdit);
  }

  get entered(): EnteredOptions {
    return { proxyHeaders: this.headers.entered, clientCertificate: this.certificate.entered };
  }

  /** The user entered something that only the server it is meant for may get. */
  get hasNew(): boolean {
    return this.headers.hasValues || this.certificate.isNew;
  }

  /** Forgets everything entered. */
  reset(): void {
    this.open = false;
    this.headers.setStored([]);
    this.certificate.reset();
  }

  /** Starts with what the Account has. */
  setStored({ proxyHeaderNames, clientCertificate }: StoredOptions): void {
    this.headers.setStored(proxyHeaderNames);
    this.certificate.setStored(clientCertificate);
  }
}
