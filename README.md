<div align="center">

<img src="docs/assets/github_social_preview_1280x640.png" alt="Paperless-AI Desktop" width="100%" />

# Paperless-AI Desktop

**An unofficial community desktop client for [Paperless-AI](https://github.com/clusterzx/paperless-ai) and [Paperless-ngx](https://github.com/paperless-ngx/paperless-ngx) on Windows, macOS and Linux.**  
Pick your folders once. The app uploads every supported file in them to your archive and keeps watching for new and changed ones.

[![CI](https://github.com/xXRoxXeRXx/paperless-ai-desktop/actions/workflows/ci.yml/badge.svg)](https://github.com/xXRoxXeRXx/paperless-ai-desktop/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/xXRoxXeRXx/paperless-ai-desktop?label=Release)](https://github.com/xXRoxXeRXx/paperless-ai-desktop/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![Platforms](https://img.shields.io/badge/Platforms-Windows%20%7C%20macOS%20%7C%20Linux-informational)
![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri&logoColor=white)

[Screenshots](#screenshots) · [Features](#features) · [Requirements](#requirements) · [Install](#install) · [Getting started](#getting-started) · [Several Accounts](#several-accounts) · [Duplicates](#duplicates-on-paperless-ngx) · [Development](#for-developers)

</div>

> [!NOTE]
> This app is an independent community project and is not made, endorsed, or supported by the Paperless-AI or Paperless-ngx maintainers. Please report bugs and feature requests for the desktop app in the [Issues](https://github.com/xXRoxXeRXx/paperless-ai-desktop/issues), and ask questions or share ideas in the [Discussions](https://github.com/xXRoxXeRXx/paperless-ai-desktop/discussions).

Looking for your phone? See the [Paperless-AI Mobile App](https://github.com/xXRoxXeRXx/paperless-ai-app) for Android and iOS.

## Screenshots

| Synchronization | Activity |
| :---: | :---: |
| <picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/sync-dark.png" /><img src="docs/assets/sync-light.png" alt="Several Accounts in the sidebar, with the sync status, problems and Watched Folders of one" width="420" /></picture> | <picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/activity-dark.png" /><img src="docs/assets/activity-light.png" alt="Activity list with uploads, a Duplicate and a new Document Version" width="420" /></picture> |
| **Connect** | **Settings** |
| <picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/connect-dark.png" /><img src="docs/assets/connect-light.png" alt="Connecting to an Instance and signing in" width="420" /></picture> | <picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/settings-dark.png" /><img src="docs/assets/settings-light.png" alt="Appearance and synchronization settings" width="420" /></picture> |

## Features

- **Watched Folders**: Add one or more folders. The app uploads every supported file in them and picks up new and changed files within seconds. Exclusion Patterns leave out what you don't want in the archive. Each folder can give its uploads a tag, `Paperless Desktop` unless you choose another.
- **Send single files**: Right-click files in your file manager and send them to your archive, without adding their folder. [More](#send-single-files)
- **One-way**: Files go from your computer to the archive, never back.
- **Your files stay untouched**: The app only reads them. It never changes, moves, renames or deletes a file or folder. Deleting a file on your computer changes nothing in the archive, and the app never deletes a Document.
- **No double uploads**: Before uploading, the app asks the archive whether it already holds the file. If it does, the file is recorded as a Duplicate and not uploaded. This also holds after crashes, network drops and restarts, with [one gap on Paperless-ngx](#duplicates-on-paperless-ngx).
- **Document Versions**: A changed file becomes a new Document Version of the Document it was uploaded as (Paperless-AI, and Paperless-ngx 3.0 or newer).
- **Several Accounts**: Use a private Paperless-AI and a company Paperless-ngx side by side, in any mix. Every Account has its own Watched Folders and synchronizes independently of the others. [More](#several-accounts)
- **Clear status**: See what is synchronized, what failed and why, and open each Document from the activity list. Retry failed files, or pause Synchronization at any time.
- **Runs in the background**: Lives in the system tray, starts with your computer and checks for updates. An update installs only when you confirm it.
- **Safe sign-in**: The API Key or API Token is kept in your system's keyring, and your password is never stored.
- **Looks at home**: Ten [languages](#languages), light and dark mode, four accent colors.

## Requirements

One of these servers (the "Instance"):

| Server | Version | Sign-in | Document Versions |
|---|---|---|---|
| **Paperless-AI** with its Built-in Archive | **version 4.9.0 or newer** | User name and password (with two-factor code), single sign-on (from 4.10), or a personal API Key | Yes |
| **Paperless-ngx** | **2.16 or newer** | User name and password (with two-factor code), single sign-on (from 3.0), or your API Token | From 3.0 |

- **Paperless-AI in Companion Mode** (its documents live in Paperless-ngx): connect the app to that **Paperless-ngx** instead. Paperless-AI still processes the documents, as it does with every upload to Paperless-ngx. If you enter the Paperless-AI address, the app tells you so.
- `https://` for the server address. Plain `http://` is accepted only for addresses in your home network (for example `192.168.x.x`, `nas.local`, `localhost`) or in a VPN such as Tailscale (`100.64.x.x` to `100.127.x.x`, or a name that points there) while that VPN is connected on this computer; the app then shows a "Not encrypted" note. If a name has local and public addresses, the app connects only to the local ones. If it has only public ones later, for example while you travel, the app sends nothing until you are back or connected to your VPN. The app connects to `http://` addresses directly, not through a proxy.
  - **Use `https://` if you take the computer to other networks.** The app cannot recognize your home network: in a hotel or café, `192.168.1.5` may be somebody else's device, and with `http://` it would receive your sign-in data and files unencrypted. This also applies to a name that points to such an address. Likewise, the app takes a `100.64.x.x` network for your VPN if your internet or mobile provider gives this computer an address from that range.
- Paperless-ngx 3.5 and newer answer only to the host names in `PAPERLESS_ALLOWED_HOSTS`. If the app reports that Paperless-ngx refuses the address, add the host name you entered there.

### Supported files

- **Paperless-AI:** PDF, images (JPG, PNG, TIFF, WebP, GIF, BMP), text (TXT, Markdown, CSV, TSV), HTML and e-mail (EML). Office files (Word, Excel, PowerPoint, OpenDocument, RTF) are uploaded when the server has Office documents turned on.
- **Paperless-ngx:** PDF, images (JPG, PNG, TIFF, WebP, GIF, BMP, HEIC) and text (TXT, Markdown, CSV). Office files (Word, Excel, PowerPoint, OpenDocument, RTF) and e-mail (EML) need Tika in Paperless-ngx (`PAPERLESS_TIKA_ENABLED`); turn on **Tika is enabled in Paperless-ngx** on the **Account** page in the app to have them uploaded.

Hidden and temporary files (`~$*`, `*.tmp`, `*.part`, `Thumbs.db`) are skipped, and each Watched Folder can exclude more with Exclusion Patterns.

## Languages

English, German, French, Spanish, Italian, Dutch, Polish, Portuguese (Brazil), Chinese (Simplified) and Japanese, the same as the [mobile app](https://github.com/xXRoxXeRXx/paperless-ai-app). The app follows the language of your computer; you can choose another one under **Settings**.

These translations have **not been read by someone who speaks the language** yet: French, Spanish, Italian, Dutch, Polish, Portuguese (Brazil), Chinese (Simplified) and Japanese. If something reads wrong, please [open an issue](https://github.com/xXRoxXeRXx/paperless-ai-desktop/issues) or send a pull request. The texts are in [src/lib/i18n/](src/lib/i18n/), and [docs/development.md](docs/development.md#languages) explains how to change them.

## Install

Download the file for your system from the [latest release](https://github.com/xXRoxXeRXx/paperless-ai-desktop/releases/latest).

| System | File |
|---|---|
| **Windows** | `Paperless-AI.Desktop_<version>_x64-setup.exe` |
| **macOS** (Apple silicon and Intel) | `Paperless-AI.Desktop_<version>_universal.dmg` |
| **Linux** | `Paperless-AI.Desktop_<version>_amd64.AppImage` or `.deb` |

> [!IMPORTANT]
> The installers are **not code-signed or notarized**, so Windows and macOS warn you the first time. Updates from within the app are signed, and the signature is checked before they are installed.

### Windows

1. Download `Paperless-AI.Desktop_<version>_x64-setup.exe`.
2. Run it. If Windows shows "Windows protected your PC" (SmartScreen), click **More info**, then **Run anyway**.
3. Follow the installer. The app starts afterwards and puts its icon in the notification area.

### macOS

1. Download `Paperless-AI.Desktop_<version>_universal.dmg` (runs on Apple silicon and Intel).
2. Open it and drag **Paperless-AI Desktop** into **Applications**.
3. The first time, macOS says the app "cannot be opened because the developer cannot be verified". Open it anyway:
   - In Finder, right-click (or Control-click) the app in Applications, choose **Open**, then **Open** again; or
   - in Terminal, remove the quarantine flag and start it normally:

     ```sh
     xattr -dr com.apple.quarantine "/Applications/Paperless-AI Desktop.app"
     ```

   On recent macOS versions the right-click route may only offer "Done"; then go to **System Settings → Privacy & Security** and click **Open Anyway**, or use the `xattr` command.
4. If your instance runs in your local network, allow the access when macOS asks for it. If the app still cannot connect, look under **System Settings → Privacy & Security → Local Network**. If the app is already allowed there, turn it off and on again, or restart the Mac.

### Linux

**Debian, Ubuntu and derivatives (.deb):**

```sh
sudo apt install "./Paperless-AI.Desktop_<version>_amd64.deb"
```

**Any distribution (AppImage):**

```sh
chmod +x "Paperless-AI.Desktop_<version>_amd64.AppImage"
"./Paperless-AI.Desktop_<version>_amd64.AppImage"
```

The AppImage needs FUSE 2 (`sudo apt install libfuse2`, on Ubuntu 24.04 `libfuse2t64`). Both update from within the app; for the .deb, your system asks for an administrator password.

The tray icon needs a desktop with system tray support. On GNOME, install the [AppIndicator and KStatusNotifierItem Support](https://extensions.gnome.org/extension/615/appindicator-support/) extension.

## Getting started

1. Enter the address of your server. The app finds out whether it is Paperless-AI or Paperless-ngx and checks the version.
2. Sign in:
   - **Paperless-AI:** with your user name and password (and the two-factor code, if you use one), or paste a personal API Key under **More options** (Paperless-AI → Settings → API keys). If your Paperless-AI offers it to apps, you can also use [single sign-on](#single-sign-on-with-paperless-ai).
   - **Paperless-ngx:** with your user name and password (and the two-factor code, if you use one), or paste your API Token under **More options**: in Paperless-ngx, open **My Profile** (the user menu at the top right) and copy the **API Auth Token**, or generate one there. From Paperless-ngx 3.0 you may also be able to use [single sign-on](#single-sign-on-with-paperless-ngx).

   The app keeps only the API Key or API Token, in your system's keyring (Windows Credential Manager, macOS Keychain, Secret Service on Linux). Your password is never stored.
3. Add one or more Watched Folders. The first scan uploads what is not in the archive yet; after that, new and changed files are picked up within seconds.

For each Account, the main window shows the sync status, files that could not be synchronized (with the reason, **Retry** and **Show in folder**) and the activity of the last 500 files, with a link to each Document. Synchronization can be paused from the window or the tray icon.

On Paperless-ngx, a file counts as synchronized only once Paperless-ngx has reported that it stored the file. Until then it stays in the queue; if Paperless-ngx refuses it, the reason appears among the files that could not be synchronized.

## Single sign-on with Paperless-AI

With Paperless-AI 4.10 or newer you can sign in with the identity provider your Paperless-AI uses, such as Authentik, Authelia or Keycloak. Choose **Sign in with single sign-on**: your browser opens, you sign in there and confirm that the app may sign in, and the browser returns to the app. If it asks whether it may open Paperless-AI Desktop, allow it.

An administrator has to allow this once in Paperless-AI, under **Settings → Sign-in → Apps that may sign in with single sign-on** (or `OIDC_APP_REDIRECT_URIS`), with this address, which is the same for the mobile app:

```text
io.github.xxroxxerxx.paperlessai:/oauth/callback
```

- **The button is missing:** no address is allowed there yet, or Paperless-AI is older than 4.10.
- **The browser says that this app may not sign in:** the address above is missing or differs. The app shows it with a copy button while it waits.
- **With `http://`** single sign-on works only if you entered the IP address of the server, not a name. Your browser could reach a name over the internet, where the app cannot protect the sign-in.
- **Behind a reverse proxy with its own sign-in or a client certificate,** your browser has to get through as well. It does not have the app's proxy headers or certificate.
- **Linux:** the AppImage registers itself for this address when you first use single sign-on, with a file in `~/.local/share/applications`. If you delete or move the AppImage, that file stays until you use single sign-on again or delete it. With a window manager alone, without a desktop such as GNOME, KDE or Xfce, the browser may not return to the AppImage: use the `.deb` or sign in with an API Key.

## Single sign-on with Paperless-ngx

If your Paperless-ngx (3.0 or newer) lets you sign in with an OpenID Connect provider such as Authentik, Authelia or Keycloak, the app shows a button **Sign in with …** for it. Your browser opens, you sign in there, and it returns to the app. If you use two-factor authentication in Paperless-ngx, the app then asks for the code.

An administrator has to set up two things at the provider, for the client that Paperless-ngx already uses there. A separate client for the app does not work, because Paperless-ngx accepts only sign-ins for its own.

1. Make it a **public** client: with PKCE and without a client secret. Remove the secret from `PAPERLESS_SOCIALACCOUNT_PROVIDERS`, too, and set `"OAUTH_PKCE_ENABLED": true` there.
2. Add this return address (redirect URI), which is the same for the mobile app, and keep the one of Paperless-ngx:

```text
io.github.xxroxxerxx.paperlessai:/oauth/callback
```

- **The button is missing:** Paperless-ngx is older than 3.0, or the provider is not set up as `openid_connect` with an `https://` address.
- **The browser shows an error, or the app says that the provider refused:** check the two points above.
- **Paperless-ngx has no user for you yet:** sign in to it in your browser once, or let it add users by itself (`PAPERLESS_SOCIAL_AUTO_SIGNUP`).
- **For the sign-in the app talks to the provider directly,** and only then. The provider gets neither your proxy headers nor your client certificate.
- The note about Linux above applies here as well.

## Behind a reverse proxy with its own sign-in

If a reverse proxy such as Authelia or Cloudflare Access checks credentials before it lets anyone through to your server, the app cannot use the proxy's sign-in page. Give it **proxy headers** instead: open **Advanced sign-in options** under the address, choose **Add header** and enter what your proxy checks. The app sends them with every request to that server and to no other. If you change the address afterwards, it asks before it sends them to the new server.

- **Cloudflare Access:** create a service token and a policy with the action **Service Auth** for it. Enter its two headers, `CF-Access-Client-Id` and `CF-Access-Client-Secret`.
- **Authelia and other forward authentication:** create a user for the app and enter a header of your own, for example `X-Proxy-Auth` with the value `Basic <base64 of user:password>`. Let the proxy pass its value on as `Authorization` in the request to Authelia only. The request to your server must keep the app's own `Authorization` header, because Paperless-ngx reads the API Token from it.

The app sets some headers itself (`Authorization`, `x-api-key`, `Cookie`, `Host`, `Content-Type` and similar), so it refuses these names. The headers belong to the Account and are stored encrypted on your computer. Its **Account** page shows their names, not their values. To change or remove them, choose **Sign in again**; if you sign out, they are deleted.

If the proxy refuses the app later, the status says "Proxy refuses access". The app tries again every few minutes, and no file counts as failed because of it.

## Behind a server that asks for a client certificate

If your server or the reverse proxy in front of it lets in only devices with a certificate (mutual TLS), open **Advanced sign-in options** under the address and choose **Choose certificate file**. You need a PKCS#12 file (`.p12` or `.pfx`) with the certificate and its private key, and the password of the file. The app checks the file on your computer and shows for whom the certificate was issued and until when it is valid. It presents the certificate, with the intermediate certificates in the file, in every connection to that server and to no other.

The certificate and its key belong to the Account and are stored encrypted on your computer; the app needs neither the file nor its password again. The **Account** page shows the certificate. To replace or remove it, choose **Sign in again**; if you sign out, it is deleted.

If the server later refuses the certificate, or it expires, the status says so. The app tries again every few minutes, and no file counts as failed because of it. If the app says that the file is encrypted in an outdated way, export the certificate again with a current program, for example OpenSSL 3.

## Send single files

You can send files that are in no Watched Folder:

1. Select one or more files and right-click them.
2. Choose the entry of the app. It starts if it is not running.
   - **Windows:** **Send to → Paperless-AI Desktop** in Explorer. On Windows 11, choose **Show more options** first.
   - **macOS:** **Services → Send to Paperless-AI Desktop** in the Finder.
   - **Linux** (.deb): **Send to Paperless-AI Desktop** in GNOME Files, Dolphin and Nemo, **Send To → Paperless-AI Desktop** in Thunar.
3. With several Accounts, choose the one to send to.

The app checks first whether the archive already holds a file, as it does for Watched Folders. It tells you which files it could not send and why; the others appear in the activity. If the Account is paused, offline or needs a new sign-in, the files wait and are uploaded once it continues. The app does not watch a sent file: if you change it, send it again. Folders cannot be sent; add them as Watched Folders.

**The entry on Windows** is added by the installer. If you don't want it, delete it from the folder `shell:sendto`; updates do not bring it back.

**The entry on macOS** belongs to the app: it appears once the app is in **Applications** and has been opened, and goes away when you delete the app. If it is missing or you don't want it, turn it on or off in **System Settings → Keyboard → Keyboard Shortcuts → Services**, under **Files and Folders**.

**The entry on Linux** comes with the .deb and goes away when you uninstall it. It does not make the app the default program for any file type. Tried with:

| File manager | Ubuntu 24.04 | Debian 13 |
|---|---|---|
| GNOME Files (Nautilus) | 46 | 48 |
| Dolphin | 23.08 | 25.04 |
| Nemo | 6.0 | 6.4 |
| Thunar | 4.18 | 4.20 |

- GNOME Files needs the package `python3-nautilus`. `apt` installs it along with the app, but an update from within the app does not. If the entry is missing, run `sudo apt install python3-nautilus`, then `nautilus -q`, and open GNOME Files again.
- The AppImage installs nothing, so it adds no entry. In a file manager that lets you define your own actions, use the command `"/path/to/the.AppImage" --send` followed by the placeholder for the selected files (often `%F`).

## Several Accounts

An Account is one user on one server. **Add account** in the sidebar signs you in to another one: a different server, or another user on the same server. You can then copy the Watched Folders of an Account you already have, including their tags and Exclusion Patterns. After that, each Account's folders are independent.

All Accounts synchronize at the same time. If one is offline, paused or needs a new sign-in, the others carry on. The sidebar shows the state of each. **Pause** in the window stops only that Account; **Pause all** in the tray menu stops all of them.

### The same folder in two Accounts

A folder can be watched by several Accounts, and its files are then uploaded for each of them.

- **On different servers**, each server gets its own Document.
- **On the same server**, two users would be uploading the same files, so the app asks before it adds the folder:
  - **Paperless-ngx** may recognize the files as duplicates of Documents that this user can't open, or keep them twice.
  - **Paperless-AI** keeps the files twice, unless both users upload to the same Library. There it recognizes them as duplicates.

Within one Account, Watched Folders cannot overlap.

### Sign out or remove an Account

Both are on the **Account** page. Neither changes your files or the Documents in the archive.

| | **Sign out** | **Remove account** |
|---|---|---|
| Account in the sidebar | Stays, shown as "Sign-in required" | Gone |
| Watched Folders and sync history | Kept | Forgotten |
| API Key or API Token on this computer | Deleted | Deleted |
| Afterwards | **Sign in again** as the same user continues where it stopped | Adding the Account again starts from the beginning: every file is checked, and files already in the archive are recorded as Duplicates |

In both cases the app also revokes the API Key in Paperless-AI if the server can be reached and no other Account in the app uses the key. An API Token stays valid in Paperless-ngx; to revoke it, generate a new one in **My Profile**.

### Moving from Paperless-AI in Companion Mode

If a Paperless-AI you are signed in to switches to Companion Mode, the app stops synchronizing that Account and offers **Add Paperless-ngx account**. Sign in to your Paperless-ngx there and copy the Watched Folders of the old Account. Every file is then checked: files already in Paperless-ngx are recorded as Duplicates, not uploaded a second time. You can remove the old Account afterwards.

## Duplicates on Paperless-ngx

Paperless-ngx 3.0 and newer keep a file that is already in the archive as a second Document and only mark it as a duplicate (a Duplicate Copy). The app checks before uploading, so this happens only for files that reach Paperless-ngx some other way, or in the gap below. When it does, the activity list says "Paperless-ngx kept a copy" with a link to it. The app never deletes the copy.

To have Paperless-ngx reject duplicates instead, set this in its configuration (recommended):

```
PAPERLESS_CONSUMER_DELETE_DUPLICATES=true
```

**Known gap after a crash.** Paperless-ngx has no way to make an upload safe to repeat. If the app crashes or the connection drops after a file was sent but before Paperless-ngx answered, the app asks Paperless-ngx for the file's checksum before sending it again. A file that Paperless-ngx is still consuming cannot be found yet, so in that window it can be uploaded a second time (on 3.x it then ends up as a Duplicate Copy). The setting above prevents the second Document. Paperless-AI's Built-in Archive does not have this gap.

## For developers

Tauri 2 with a Rust backend (`src-tauri/`) and a SvelteKit + Svelte 5 + Tailwind 4 frontend (`src/`). For one Account the app talks to exactly one API: a Paperless-AI Instance's `/api/*`, or a Paperless-ngx Instance's `/api/*` with an API Token. The one exception is the identity provider of a Paperless-ngx Instance, during a single sign-on ([ADR-0012](docs/adr/0012-sign-in-at-the-identity-provider-of-a-paperless-ngx-instance.md)).

- [GLOSSARY.md](GLOSSARY.md): the words used in code, UI and docs (Instance, Watched Folder, Local File, Duplicate, Duplicate Copy, Document Version, …).
- [docs/adr/](docs/adr/): architecture decisions; [ADR-0004](docs/adr/0004-paperless-ngx-directly-instead-of-companion-mode.md) explains why the app talks to Paperless-ngx directly instead of through Paperless-AI in Companion Mode.
- [docs/prd/multiple-accounts.md](docs/prd/multiple-accounts.md), [docs/prd/paperless-ngx-instance.md](docs/prd/paperless-ngx-instance.md) and [docs/prd/desktop-sync-client-v1.md](docs/prd/desktop-sync-client-v1.md): scope and acceptance criteria.
- [docs/development.md](docs/development.md): pitfalls, demo addresses of the fake, how to release.
- Companion Mode gaps upstream, which led to ADR-0004: [clusterzx/paperless-ai#1080](https://github.com/clusterzx/paperless-ai/issues/1080) (no checksums), [#1081](https://github.com/clusterzx/paperless-ai/issues/1081) (no outcome of forwarded uploads), [#1082](https://github.com/clusterzx/paperless-ai/issues/1082) (no Document Versions).

Prerequisites: Node.js 22, Rust stable and the [Tauri system dependencies](https://tauri.app/start/prerequisites/) for your OS.

```sh
npm ci
npm run dev          # every screen in a plain browser, backed by a fake (http://localhost:1420)
npm run build        # needed once before any cargo command
npx tauri dev        # the real app

npm run check && npm test
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Releases: bump the version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`, then push a tag `v<version>`. The release workflow builds the installers and a signed `latest.json` into a draft GitHub Release; publish the draft to ship the update. It needs the repository secret `TAURI_SIGNING_PRIVATE_KEY` (the updater's private key). Add `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` only if that key has a password: GitHub refuses empty secrets, and a missing one reads as an empty password.

## License

[MIT](LICENSE)
