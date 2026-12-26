---
status: accepted
---

# For single sign-on to Paperless-ngx the client talks to the identity provider the Instance names

Paperless-ngx 3.0 and newer have a sign-in for apps (django-allauth, `/api/auth/headless/`). In it the Instance never sees the browser: the app signs the user in at the identity provider itself, gets an `id_token` there and hands it to the Instance, which answers with the user's API Token. So the client has to talk to one more server. This is the only exception to "one Account, one API" (ADR-0001, ADR-0004), and it follows ADR 0006 of the mobile app.

- **Only the addresses the Instance names.** `GET /api/auth/headless/app/v1/config` lists the providers with the address of their discovery document. The client reads that document and uses only the authorization and token endpoints in it. The window sends just the id of the chosen provider; the backend asks the Instance again.
- **Only while the user signs in.** Afterwards the client keeps nothing but the API Token. The code, the provider's tokens, the cookies and the PKCE verifier are in memory for that one sign-in, and never in the log. The provider's texts are shown but not logged, because they could repeat what was sent.
- **Always `https://`,** even when the Instance is on a local `http://` address, and no redirects. Because the browser opens only the provider, single sign-on works at such an Instance by name, too, unlike with Paperless-AI (ADR-0011).
- **Neither Proxy Headers nor the Client Certificate.** They are for the Instance (ADR-0009, ADR-0010). The provider gets a client of its own that does not know them.
- **The browser, the return address and `state` are those of ADR-0011.**
- **The scope is the administrator's.** The client reads it from the address the Instance would send a browser to, without following it, so that Paperless-ngx gets the same claims, such as groups. When that fails it asks for `openid profile email`.

## Considered Options

- **Sign in to Paperless-ngx in a web view and read the API Token with the session.** Rejected for the reasons in ADR-0011.
- **A client of its own for the app at the provider.** Paperless-ngx takes only an `id_token` issued for the client it knows. As a second provider in Paperless-ngx it would give each user a second linked account and the web page a second button. Rejected.

## Consequences

- The app cannot keep a secret, so the client Paperless-ngx uses at the provider has to be public (PKCE) and allow the return address. The app shows this while it waits and when the provider or Paperless-ngx refuses.
- A user whom Paperless-ngx does not know yet, and does not add by itself (`PAPERLESS_SOCIAL_AUTO_SIGNUP`), has to sign in there once in the browser.
- With two-factor authentication Paperless-ngx answers with a session for the code. Like the ticket of Paperless-AI, it goes to the window and back. Recovery codes work here, unlike with `POST /api/token/`.
- Google, GitHub and other providers without an OpenID Connect discovery document get no button. Pasting the API Token works everywhere.
