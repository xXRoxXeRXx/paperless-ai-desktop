---
status: accepted
---

# A Client Certificate is read once from a PKCS#12 file, and the client keeps the certificate, not the file

Some users let only devices with a certificate reach their Instance (mutual TLS). So the user can choose a Client Certificate for an Account, and the client presents it in every TLS handshake with that Account's Instance, from the address check to the revocation of the API Key. It is part of the connection settings, like the Proxy Headers (ADR-0009), and follows the same rules: no other server gets it, and the client asks before it uses it for a new address.

- The user chooses a PKCS#12 file and enters its password. The backend checks both before it sends anything: the size (256 KiB at most), the encryption, the password, and that the private key fits the certificate. Each problem has its own message.
- The client stores the certificate chain and the private key as in ADR-0008, not the file or its password. It needs neither again, and a password is often used for more than one thing.
- The window gets only the subject, the expiry and a number that stands for the certificate. The certificate stays in the backend, which forgets it once the user has signed in or left the connect screen, so neither it nor the key can end up in the window or a log.
- A missing, refused and expired certificate are told apart: the server says only that it wants another one, by a TLS alert or, as nginx does, by a page with the status 400. Whether the client presented one, and whether it has expired, the client knows itself.
- Synchronization then names the cause, tries again every five minutes and leaves the files alone.

## Considered Options

- **The certificate store of the operating system.** The private key could stay there, but each system needs its own integration, on Linux there is no common store, and rustls does not support it. Rejected for now.
- **PEM files.** They need two files, and users of the mobile app have a PKCS#12 file already. Rejected.
- **Keeping the file and its password**, and opening it at each start. It stores a second secret without need. Rejected.

## Consequences

- A TLS 1.3 server checks the certificate after the client has finished its part of the handshake. A server written in Go (Traefik, Caddy) then closes the connection while the first request arrives, and its alert can be lost. When a connection to an `https://` address breaks without a reason, the client therefore connects once more and waits one second before it sends anything, so the alert can arrive.
- A TLS 1.2 server may have only the general alert `handshake_failure` for a missing certificate. The same alert means that both sides have no encryption in common, which is rare; the message is wrong then.
- PKCS#12 files with MD5 or DES are refused, because the client does not implement them. The message asks the user to export the certificate again.
- When a proxy of the operating system is reached by `https://` and asks for a certificate, it gets the Client Certificate, too.
- Signing out deletes the certificate with the other credentials, so it has to be chosen again.
