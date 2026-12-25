---
status: accepted
---

# Single sign-on runs in the system browser, which returns to the app through a URL scheme

Paperless-AI 4.10 and newer let apps sign in with single sign-on. The client opens the Instance's sign-in page in the system browser. After the identity provider, and after the user has confirmed the app there, the browser returns to `io.github.xxroxxerxx.paperlessai:/oauth/callback` with a one-time code. The client exchanges the code for an API Key at the Instance and goes on as after a password sign-in. It never talks to the identity provider, so ADR-0001 holds.

- **The return address is the one of the mobile app and never changes.** Administrators enter it in Paperless-AI, which compares it exactly. One entry allows both apps.
- **Only the waiting sign-in can use a return.** The code is bound to a PKCE verifier (S256), and the return must have the random `state` of the sign-in. Any other return is ignored and neither ends nor replaces the one that waits. Verifier, `state` and code are in memory only and never in the log, nor are the addresses that contain them.
- **The installers register the scheme** (`plugins.deep-link` in `tauri.conf.json`). On Windows and Linux the return is a second start of the app with the address as its only argument, which the single-instance plugin hands to the running copy. On macOS it is an event. An AppImage has no installer, so the client registers it when the user starts a single sign-on: that writes one `.desktop` file to `~/.local/share/applications`. Nothing is written before that.
- **Over plain HTTP only for an IP address.** The client checks where a name points before it sends anything, but the browser looks the name up itself and could reach a public server.

## Considered Options

- **A web view inside the app.** It sees the user's password at the identity provider, does not know the sessions and passkeys of the browser, and many providers refuse it. Rejected.
- **A web server on `127.0.0.1` for the return.** It needs no registration, but Paperless-AI compares the address exactly, so the port would have to be fixed and could be taken. It would also be a second address for administrators to allow. Rejected.
- **`tauri-plugin-deep-link` for the registration at runtime.** It reads the arguments when the app starts and panics when one is not Unicode, which a file sent from the file manager can be. It also starts its tools with the libraries of the AppImage. Rejected: the client registers the scheme itself (`system_browser.rs`), and only the bundler still reads `plugins.deep-link`.

## Consequences

- When the address is not allowed, or the user cancels at the identity provider, Paperless-AI shows that in the browser and does not return to the app. The client cannot know it. While it waits it therefore shows the return address and where an administrator enters it.
- The browser sends neither Proxy Headers (ADR-0009) nor the Client Certificate (ADR-0010). The user has to get past such a proxy in the browser, too. The exchange of the code comes from the client and has both.
- Without a D-Bus session bus on Linux, or in two sessions of the same Windows user, the return can reach another copy of the app, which ignores it. Pasting an API Key works everywhere.
- An AppImage that is deleted leaves its `.desktop` file behind.
- Without a desktop environment such as GNOME, KDE or Xfce, `xdg-open` 1.1 (tested on Ubuntu 22.04 and 24.04) cannot start a program whose entry has the path in quotes. The client therefore quotes the path of the AppImage only when it has to, for example because of a space. The `.deb` works there.
- An AppImage changes variables such as `LD_LIBRARY_PATH`, so the client starts the browser and the tools for the registration without the entries that point into the AppImage. Programs that inherit them may not start.
