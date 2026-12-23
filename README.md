# Paperless-AI Desktop

A desktop app for Windows, macOS and Linux that brings your local documents into your archive: [Paperless-AI](https://github.com/clusterzx/paperless-ai) with its Built-in Archive, or [Paperless-ngx](https://github.com/paperless-ngx/paperless-ngx).

You pick one or more **Watched Folders**. The app finds every supported file in them, keeps watching for new and changed files, and uploads each one to your server. It runs in the system tray, starts with your computer and updates itself.

- **One-way.** Files go from your computer to the archive, never back.
- **Your files stay untouched.** The app only reads them. It never changes, moves, renames or deletes a file or folder. Deleting a file on your computer changes nothing in the archive, and the app never deletes a Document.
- **No double uploads.** Before uploading, the app asks the archive whether it already holds the file. If it does, the file is recorded as a Duplicate and not uploaded. The app also survives crashes, network drops and restarts; see [Duplicates on Paperless-ngx](#duplicates-on-paperless-ngx) for the one gap.
- **Changed files** become a new Document Version of the Document they were uploaded as (Paperless-AI, and Paperless-ngx 3.0 or newer).
- German and English, light and dark mode.

## Requirements

One of these servers (the "Instance"):

| Server | Version | Sign-in | Document Versions |
|---|---|---|---|
| **Paperless-AI** with its Built-in Archive | **version 4.9.0 or newer** | User name and password (with two-factor code), or a personal API Key | Yes |
| **Paperless-ngx** | **2.16 or newer** | API Token | From 3.0 |

- **Paperless-AI in Companion Mode** (its documents live in Paperless-ngx): connect the app to that **Paperless-ngx** instead, with an API Token. Paperless-AI still processes the documents, as it does with every upload to Paperless-ngx. If you enter the Paperless-AI address, the app tells you so.
- `https://` for the server address. Plain `http://` is accepted only for addresses in your home network (for example `192.168.x.x`, `nas.local`, `localhost`); the app then shows a "Not encrypted" note. If the name points outside your home network later, for example while you travel, the app sends nothing until you are back. The app connects to `http://` addresses directly, not through a proxy.
- Paperless-ngx 3.5 and newer answer only to the host names in `PAPERLESS_ALLOWED_HOSTS`. If the app reports that Paperless-ngx refuses the address, add the host name you entered there.

### Supported files

- **Paperless-AI:** PDF, images (JPG, PNG, TIFF, WebP, GIF, BMP), text (TXT, Markdown, CSV, TSV), HTML and e-mail (EML). Office files (Word, Excel, PowerPoint, OpenDocument, RTF) are uploaded when the server has Office documents turned on.
- **Paperless-ngx:** PDF, images (JPG, PNG, TIFF, WebP, GIF, BMP, HEIC) and text (TXT, Markdown, CSV). Office files (Word, Excel, PowerPoint, OpenDocument, RTF) and e-mail (EML) need Tika in Paperless-ngx (`PAPERLESS_TIKA_ENABLED`); turn on **Settings → Account → Tika is enabled in Paperless-ngx** in the app to have them uploaded.

Hidden and temporary files (`~$*`, `*.tmp`, `*.part`, `Thumbs.db`) are skipped, and each Watched Folder can exclude more with Exclusion Patterns.

## Install

Download the file for your system from the [latest release](https://github.com/xXRoxXeRXx/paperless-ai-desktop/releases/latest).

The installers are **not code-signed or notarized**, so Windows and macOS warn you the first time. Once installed, the app updates itself with updates that are signed and checked before they are installed.

### Windows

1. Download `Paperless-AI Desktop_<version>_x64-setup.exe`.
2. Run it. If Windows shows "Windows protected your PC" (SmartScreen), click **More info**, then **Run anyway**.
3. Follow the installer. The app starts afterwards and puts its icon in the notification area.

### macOS

1. Download `Paperless-AI Desktop_<version>_universal.dmg` (runs on Apple silicon and Intel).
2. Open it and drag **Paperless-AI Desktop** into **Applications**.
3. The first time, macOS says the app "cannot be opened because the developer cannot be verified". Open it anyway:
   - In Finder, right-click (or Control-click) the app in Applications, choose **Open**, then **Open** again; or
   - in Terminal, remove the quarantine flag and start it normally:

     ```sh
     xattr -dr com.apple.quarantine "/Applications/Paperless-AI Desktop.app"
     ```

   On recent macOS versions the right-click route may only offer "Done"; then go to **System Settings → Privacy & Security** and click **Open Anyway**, or use the `xattr` command.

### Linux

**Debian, Ubuntu and derivatives (.deb):**

```sh
sudo apt install "./Paperless-AI Desktop_<version>_amd64.deb"
```

**Any distribution (AppImage):**

```sh
chmod +x "Paperless-AI Desktop_<version>_amd64.AppImage"
"./Paperless-AI Desktop_<version>_amd64.AppImage"
```

The AppImage needs FUSE 2 (`sudo apt install libfuse2`, on Ubuntu 24.04 `libfuse2t64`). Only the AppImage updates itself; for the .deb, install the new version from the releases page.

The tray icon needs a desktop with system tray support. On GNOME, install the [AppIndicator and KStatusNotifierItem Support](https://extensions.gnome.org/extension/615/appindicator-support/) extension.

## Getting started

1. Enter the address of your server. The app finds out whether it is Paperless-AI or Paperless-ngx and checks the version.
2. Sign in:
   - **Paperless-AI:** with your user name and password (and the two-factor code, if you use one), or paste a personal API Key (Paperless-AI → Settings → API keys).
   - **Paperless-ngx:** paste your API Token. In Paperless-ngx, open **My Profile** (the user menu at the top right) and copy the **API Auth Token**, or generate one there.

   The app keeps only the API Key or API Token, in your system's keyring (Windows Credential Manager, macOS Keychain, Secret Service on Linux). Your password is never stored.
3. Add one or more Watched Folders. The first scan uploads what is not in the archive yet; after that, new and changed files are picked up within seconds.

The main window shows the sync status, files that could not be synchronized (with the reason, **Retry** and **Show in folder**) and the activity of the last 500 files, with a link to each Document. Synchronization can be paused from the window or the tray icon.

On Paperless-ngx, a file counts as synchronized only once Paperless-ngx has reported that it stored the file. Until then it stays in the queue; if Paperless-ngx refuses it, the reason appears among the files that could not be synchronized.

Signing out of Paperless-ngx removes the API Token from this computer, but the token stays valid in Paperless-ngx. To revoke it, generate a new one in **My Profile**.

### Moving from Paperless-AI in Companion Mode

If the Paperless-AI you are signed in to switches to Companion Mode, the app stops synchronizing and asks you to sign in to your Paperless-ngx. Because that is a different Account, the app asks whether to reset the sync history. After the reset, every file is checked again: files already in Paperless-ngx are recorded as Duplicates, not uploaded a second time.

## Duplicates on Paperless-ngx

Paperless-ngx 3.0 and newer keep a file that is already in the archive as a second Document and only mark it as a duplicate (a Duplicate Copy). The app checks before uploading, so this happens only for files that reach Paperless-ngx some other way, or in the gap below. When it does, the activity list says "Paperless-ngx kept a copy" with a link to it. The app never deletes the copy.

To have Paperless-ngx reject duplicates instead, set this in its configuration (recommended):

```
PAPERLESS_CONSUMER_DELETE_DUPLICATES=true
```

**Known gap after a crash.** Paperless-ngx has no way to make an upload safe to repeat. If the app crashes or the connection drops after a file was sent but before Paperless-ngx answered, the app asks Paperless-ngx for the file's checksum before sending it again. A file that Paperless-ngx is still consuming cannot be found yet, so in that window it can be uploaded a second time (on 3.x it then ends up as a Duplicate Copy). The setting above prevents the second Document. Paperless-AI's Built-in Archive does not have this gap.

## For developers

Tauri 2 with a Rust backend (`src-tauri/`) and a SvelteKit + Svelte 5 + Tailwind 4 frontend (`src/`). For one Account the app talks to exactly one API: a Paperless-AI Instance's `/api/*`, or a Paperless-ngx Instance's `/api/*` with an API Token.

- [GLOSSARY.md](GLOSSARY.md): the words used in code, UI and docs (Instance, Watched Folder, Local File, Duplicate, Duplicate Copy, Document Version, …).
- [docs/adr/](docs/adr/): architecture decisions; [ADR-0004](docs/adr/0004-paperless-ngx-directly-instead-of-companion-mode.md) explains why the app talks to Paperless-ngx directly instead of through Paperless-AI in Companion Mode.
- [tasks/prd-paperless-ngx-instance.md](tasks/prd-paperless-ngx-instance.md) and [tasks/prd-desktop-sync-client-v1.md](tasks/prd-desktop-sync-client-v1.md): scope and acceptance criteria.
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
