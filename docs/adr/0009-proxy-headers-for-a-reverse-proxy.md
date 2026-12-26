---
status: accepted
---

# Proxy Headers get the client past a reverse proxy, and only the Instance's own refusal ends a sign-in

Some users put a reverse proxy with its own access check (Authelia, Cloudflare Access) in front of their Instance. The client cannot use its sign-in page. So the user can enter Proxy Headers for an Account, and the client sends them with every request to that Account's Instance, from the address check to the revocation of the API Key. This follows ADR 0005 of the mobile app, so the same proxy setup serves both apps.

- They are the default headers of the one HTTP client that every request to an Instance is made with, so no call can forget them. No other server gets them: when the user changes the address, the client asks before it sends them there.
- Names that the client or HTTP sets itself are refused, so a Proxy Header can never replace the API Key or API Token. Values are one line of visible ASCII. The backend checks both before it sends anything.
- They are stored as in ADR-0008. The window gets only the names. When the user signs in again without a new value, the backend fills in the stored one, but only for the address it was stored for. While the stored headers cannot be read, there is no sign-in, because it would replace them.
- Redirects are still never followed. A redirect, or a 401 or 403 without the Instance's own JSON error body, counts as an answer of the proxy. Synchronization then shows "Proxy refuses access", tries again every five minutes and leaves the files alone, instead of claiming that the API Key is invalid.

## Considered Options

- **Let the proxy pass `/api/*` through without a check.** It gives up the protection the user set up. Rejected as the only way, but still possible.
- **Credentials in `Authorization`.** Paperless-ngx reads the API Token from it. `Proxy-Authorization` is meant for forward proxies, and reverse proxies drop it. Rejected.
- **The proxy's sign-in page in a web view, and its cookie.** The cookie expires, and Synchronization runs without a user. Rejected.

## Consequences

- With forward authentication the user has to map a header of their own, such as `X-Proxy-Auth`, to `Authorization` in the proxy. The README explains it.
- A firewall may refuse one upload with a 403 because of its content. After such a 403 the client makes one small request: if that gets through, only this file fails; otherwise Synchronization waits.
- A redirect from `http://` to `https://` looks the same as a sign-in page, so the message asks the user to check the address, too.
- Signing out deletes the headers with the other credentials, so they have to be entered again.
