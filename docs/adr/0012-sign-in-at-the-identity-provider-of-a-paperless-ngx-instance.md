---
status: accepted
---

# For single sign-on to Paperless-ngx the client talks to the identity provider the Instance names

Paperless-ngx 3.0 and newer have a sign-in for apps (django-allauth, `/api/auth/headless/`). In it the Instance never sees the browser: the app signs the user in at the identity provider itself, gets an `id_token` there and hands it to the Instance, which answers with the user's API Token. So the client has to talk to one more server. This is the only exception to "one Account, one API" (ADR-0001, ADR-0004), and it follows ADR 0006 of the mobile app.

- **Only the addresses the Instance names.** `GET /api/auth/headless/app/v1/config` lists the providers with the address of their discovery document. The client reads that document and uses only the authorization and token endpoints in it. The window sends just the id of the chosen provider; the backend asks the Instance again.
- **Only while the user signs in.** Afterwards the client keeps nothing but the API Token. The code, the provider's tokens, the cookies and the PKCE verifier are in memory for that one sign-in, and never in the log. The provider's texts are shown but not logged, because they could repeat what was sent.
- **Always `https://`,** even when the Instance is on a local `http://` address, and no redirects. Because the browser opens only the provider, single sign-on works at such an Instance by name, too, unlike with Paperless-AI (ADR-0011).
- **The user sees where the sign-in goes before the browser opens.** The app names the host of the sign-in page, and the one that gets the code when that is another. The backend keeps the sign-in until the user continues and does not ask the Instance again, so the hosts shown are the ones used. This is for `https://` Instances, too.
- **Neither Proxy Headers nor the Client Certificate.** They are for the Instance (ADR-0009, ADR-0010). The provider gets a client of its own that does not know them.
- **The browser, the return address and `state` are those of ADR-0011.**
- **The scope is the administrator's.** The client reads it from the address the Instance would send a browser to, without following it, so that Paperless-ngx gets the same claims, such as groups. When that fails it asks for `openid profile email`.

## Accepted risk: an Instance on `http://`

The client learns the provider's address from the Instance. Over plain `http://`, someone who can change the traffic, or whose device has the Instance's address in another network, can name a provider of their own. The browser then opens a page of theirs, which can ask for the user's password. Or they name the real sign-in page with a token endpoint of theirs, get the code with the PKCE verifier, and exchange it for the user's tokens at the provider. `https://` to the provider does not help, because the attacker chooses which provider that is.

The app shows the hosts before it opens the browser, so a user who knows their provider can notice both. It cannot tell them apart itself.

The rest is accepted. Whoever can do that at an `http://` Instance also gets the `id_token` and the API Token, which the client sends there unencrypted, and the password of a password sign-in. Single sign-on adds the provider's page and tokens to that. The README tells users to use `https://` when they take the computer to other networks.

## Considered Options

- **Sign in to Paperless-ngx in a web view and read the API Token with the session.** Rejected for the reasons in ADR-0011.
- **Single sign-on only at an `https://` Instance.** It would close the risk above, but also take single sign-on from everyone who runs Paperless-ngx on `http://` at home, where the API Token is unencrypted anyway. Rejected.
- **The rule of ADR-0011 (over `http://` only for an IP address).** It is about the browser looking up the Instance's name, which does not happen here. Traffic to an IP address can be changed just as well. Rejected.
- **Check that the endpoints are on the host of the discovery document, or check its `issuer`.** Whoever names the document also writes it, so both checks pass, and some providers, such as Google, use several hosts. Rejected.
- **A client of its own for the app at the provider.** Paperless-ngx takes only an `id_token` issued for the client it knows. As a second provider in Paperless-ngx it would give each user a second linked account and the web page a second button. Rejected.

## Consequences

- The app cannot keep a secret, so the client Paperless-ngx uses at the provider has to be public (PKCE) and allow the return address. The app shows this while it waits and when the provider or Paperless-ngx refuses.
- A user whom Paperless-ngx does not know yet, and does not add by itself (`PAPERLESS_SOCIAL_AUTO_SIGNUP`), has to sign in there once in the browser.
- With two-factor authentication Paperless-ngx answers with a session for the code. Like the ticket of Paperless-AI, it goes to the window and back. Recovery codes work here, unlike with `POST /api/token/`.
- Google, GitHub and other providers without an OpenID Connect discovery document get no button. Pasting the API Token works everywhere.
