# Paperless-AI Desktop

A desktop app for Windows, macOS and Linux that brings your local documents into [Paperless-AI](https://github.com/clusterzx/paperless-ai).

You pick one or more **Watched Folders**. The app finds every supported file in them, keeps watching for new and changed files, and uploads each one to your Paperless-AI server. It runs in the system tray, starts with your computer and updates itself.

- **One-way.** Files go from your computer to Paperless-AI, never back.
- **Your files stay untouched.** The app only reads them. It never changes, moves, renames or deletes a file or folder. Deleting a file on your computer changes nothing in Paperless-AI.
- **No double uploads.** A file the archive already holds is recorded as a Duplicate and not uploaded again (see [Companion Mode](#companion-mode-and-duplicates) for the exception). The app also survives crashes, network drops and restarts without uploading a file twice.
- **Changed files** become a new Document Version of the Document they were uploaded as (Built-in Archive only).
- German and English, light and dark mode.

## Requirements

- A Paperless-AI server (the "Instance"), **version 4.9.0 or newer**. Both archive modes work:
  - **Built-in Archive**: Paperless-AI keeps the documents itself.
  - **Companion Mode**: Paperless-AI forwards uploads to Paperless-ngx.
- An account on that server, or a personal API Key (Paperless-AI → Settings → API keys).
- `https://` for the server address. Plain `http://` is accepted only for addresses in your home network (for example `192.168.x.x`, `nas.local`, `localhost`); the app then shows a "Not encrypted" note.

Supported files: PDF, images (JPG, PNG, TIFF, WebP, GIF, BMP), text (TXT, Markdown, CSV, TSV), HTML and e-mail (EML). Office files (Word, Excel, PowerPoint, OpenDocument, RTF) are uploaded when the server has Office documents turned on. Hidden and temporary files (`~$*`, `*.tmp`, `*.part`, `Thumbs.db`) are skipped, and each Watched Folder can exclude more with Exclusion Patterns.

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

1. Enter the address of your Paperless-AI server. The app checks the version and shows the archive mode.
2. Sign in with your user name and password (and the two-factor code, if you use one), or paste a personal API Key. The app keeps only an API Key, in your system's keyring (Windows Credential Manager, macOS Keychain, Secret Service on Linux). Your password is never stored.
3. Add one or more Watched Folders. The first scan uploads what is not in the archive yet; after that, new and changed files are picked up within seconds.

The main window shows the sync status, files that could not be synchronized (with the reason, **Retry** and **Show in folder**) and the activity of the last 500 files. Synchronization can be paused from the window or the tray icon.

## Companion Mode and duplicates

In Companion Mode the server cannot yet tell the app which files the archive already holds ([clusterzx/paperless-ai#1080](https://github.com/clusterzx/paperless-ai/issues/1080)). The app therefore uploads every file it has not uploaded itself. A file that is already in Paperless-ngx, for example from an earlier import, is added a second time: Paperless-ngx 3.0 and newer keeps duplicates by default and only marks them.

To have Paperless-ngx reject duplicates instead, set this in its configuration:

```
PAPERLESS_CONSUMER_DELETE_DUPLICATES=true
```

The app shows this warning when you add a Watched Folder in Companion Mode.

Other Companion Mode limits, until the server supports them:

- The server only reports that an upload was forwarded, not whether Paperless-ngx stored it, so there is no link to the Document in the activity list ([#1081](https://github.com/clusterzx/paperless-ai/issues/1081)).
- A changed file becomes a new Document instead of a new Document Version ([#1082](https://github.com/clusterzx/paperless-ai/issues/1082)).

## For developers

Tauri 2 with a Rust backend (`src-tauri/`) and a SvelteKit + Svelte 5 + Tailwind 4 frontend (`src/`). The app talks only to the Paperless-AI API, never to Paperless-ngx directly.

- [GLOSSARY.md](GLOSSARY.md): the words used in code, UI and docs (Instance, Watched Folder, Local File, Duplicate, Document Version, …).
- [docs/adr/](docs/adr/): architecture decisions.
- [tasks/prd-desktop-sync-client-v1.md](tasks/prd-desktop-sync-client-v1.md): scope and acceptance criteria of v1.
- Upstream issues the app works around: [clusterzx/paperless-ai#1080](https://github.com/clusterzx/paperless-ai/issues/1080) (checksums in Companion Mode), [#1081](https://github.com/clusterzx/paperless-ai/issues/1081) (outcome of forwarded uploads), [#1082](https://github.com/clusterzx/paperless-ai/issues/1082) (Document Versions in Companion Mode).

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
