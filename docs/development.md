# Development notes

What the code does not tell you. Setup and commands are in the [README](../README.md#for-developers).

## Toolchain

- On a fresh checkout run `npm run build` once before any cargo command: `tauri::generate_context!` panics at compile time when `build/` is missing.
- On Windows, run npm from a path with an uppercase drive letter (`D:\…`). From `d:\…` Vitest can load itself twice, and every suite fails with "Cannot read properties of undefined (reading 'config')".
- SvelteKit 3 has no `$lib`: use the `#lib/…` imports from `package.json`. `$app/environment` is now `$app/env`.
- Import Lucide icons one by one (`lucide-svelte/icons/circle-check`). The package barrel makes the tests several times slower.
- There is no Prettier. Keep the existing style of about 120 columns by hand.
- After adding a dependency run `npm run licenses`, otherwise a test fails.
- `cargo test` and `clippy --all-targets` also enable the features of the dev-dependencies. Run a plain `cargo clippy -- -D warnings` too.
- Never edit a migration that has shipped: sqlx checks its checksum. Add a new one, in the directory of its database (see below).

## Local data

The app data directory is `%APPDATA%\io.github.xxroxxerxx.paperless-ai-desktop` on Windows, `~/Library/Application Support/io.github.xxroxxerxx.paperless-ai-desktop` on macOS and `~/.local/share/io.github.xxroxxerxx.paperless-ai-desktop` on Linux. It holds two kinds of SQLite databases ([ADR-0006](adr/0006-one-database-file-per-account.md)):

| File | Content | Migrations |
|---|---|---|
| `app.db` | The Account list and the app settings | `src-tauri/migrations/app/` |
| `accounts/<id>.db` | Everything of one Account: Watched Folders, Local Files, Activity, remote checksums, pause state, Instance settings | `src-tauri/migrations/account/` |

- The databases run in WAL mode: copy or delete a file together with its `-wal` and `-shm` files, and only while the app is closed.
- At start the app deletes every `accounts/<id>.db` whose id is not in the Account list. Deleting `app.db` therefore loses all Accounts.
- API Keys and API Tokens are in the OS keyring: service `paperless-ai-desktop`, entry `account-<id>`.
- The secrets of an Account's connection settings (Proxy Headers, Client Certificate) are in `connections/<id>-<random>.bin` in the app data directory, encrypted with a key from that entry ([ADR-0008](adr/0008-connection-secrets-in-an-encrypted-file.md)). An Account without such secrets has no file.
- The Microsoft Store copy ([ADR-0013](adr/0013-microsoft-store-package-beside-the-installer.md)) adds `.store` to the folder name and has the keyring service `paperless-ai-desktop-store`. Windows redirects its folders: Explorer finds them under `%LOCALAPPDATA%\Packages\<package family name>\LocalCache\` in `Roaming` and `Local`.
- `paperless-ai-desktop.db` is from builds before several Accounts. Nothing reads or deletes it.

## One running copy

`tauri-plugin-single-instance` ends a second start and shows the window of the running copy. The lock is named after the app identifier, so a build with the same identifier does not start while the installed app runs: it only brings that one to the front. To run a build next to it, with its own data directory, set another identifier: `TAURI_CONFIG='{"identifier":"io.github.xxroxxerxx.paperless-ai-desktop.dev"}'`. The keyring entries are still shared: do not sign in or remove an Account there.

A start with `--send <path>…` hands the files to the running copy, or keeps them until its own window is ready ([sent_files.rs](../src-tauri/src/sent_files.rs)). The "Send to" entry of Windows does this. The installer creates it ([installer-hooks.nsh](../src-tauri/windows/installer-hooks.nsh)), so `npx tauri dev` has none: start the built `.exe` with `--send` instead. The entry is named after `productName`; to test an installer next to the installed app, also change `productName` and `mainBinaryName`, because the installer closes every running program with the same `.exe` name.

On macOS the entry is a Service, declared in [Info.plist](../src-tauri/Info.plist) and answered by [finder_service.rs](../src-tauri/src/finder_service.rs). It needs no installer and no notarization, and it goes away with the app; a Quick Action would be a file of its own in `~/Library/Services` that stays behind. macOS passes the files as a call to the running app, not as `--send`. Only a bundled app has the entry, so test it with `npx tauri build --bundles app` and the app in `/Applications`. macOS caches Services: after a change run `/System/Library/CoreServices/pbs -update` and restart the Finder. `NSPortName` has to be the name of the app, so change it together with `productName`.

On Linux the `.deb` installs one entry per file manager from [src-tauri/linux/](../src-tauri/linux/) (`bundle.linux.deb.files` in `tauri.conf.json`), each of which runs `paperless-ai-desktop --send` with the files. There is no "Open with" entry on purpose: a `.desktop` file with `MimeType=` becomes the default program for every type that has no other default, and even took PDF from another program in a test on Ubuntu 24.04. GNOME Files has no declarative entries, so its entry is a Python extension that needs `python3-nautilus`, a recommended package of the `.deb`. It is not a dependency, because the in-app update installs the `.deb` with `dpkg -i`: that ignores recommended packages, but fails on a missing dependency. The AppImage has no entry: it installs nothing, and a file written into the home directory would stay behind.

After a single sign-on the browser starts the app with `io.github.xxroxxerxx.paperlessai:/oauth/callback?…` as its only argument ([single_sign_on.rs](../src-tauri/src/single_sign_on.rs), [ADR-0011](adr/0011-single-sign-on-in-the-system-browser.md), for Paperless-ngx [ADR-0012](adr/0012-sign-in-at-the-identity-provider-of-a-paperless-ngx-instance.md)); on macOS it is an event, and only a bundled app gets it. On Windows and with an AppImage, starting a single sign-on makes the copy that runs the handler of the scheme, a debug build too ([system_browser.rs](../src-tauri/src/system_browser.rs)). The installed app takes it back the same way.

The plugin does not find the running copy in these cases, and a second one starts:

- Linux without a D-Bus session bus.
- macOS, for a second OS user while another one runs the app: the socket in `/tmp` belongs to the first user.
- Windows, for the same user in two sessions, such as a local and a Remote Desktop one.

## Tests

- Do not combine `#[tokio::test(start_paused = true)]` with `db::test_pool()`: the auto-advanced time fires the pool's acquire timeout. Make the period a parameter and test in real time.
- NTFS updates a folder's modification time lazily. Do not assert it.
- `cargo test -- --ignored` also runs the tests against the real keyring and against real servers.
- The Paperless-ngx fixtures are recorded with [scripts/ngx-fixtures](../scripts/ngx-fixtures/README.md). Do not edit them by hand.

## Languages

`src/lib/i18n/` holds one file per language. `en.json` is the source.

To add or change a string:

1. Put it into `en.json` and into **all** other languages, under the same key. Tests fail on missing or extra keys, other placeholders, missing plural categories and translated product names.
2. Use the words and the form of address from [terms.md](../src/lib/i18n/terms.md).
3. A count that can exceed 999 is `{count, number}` or, in a plural, `#`, so it gets the separators of the language. Polish needs `one`, `few`, `many` and `other`; Chinese and Japanese only `other`.
4. An apostrophe directly before a brace (`l'{name}`) switches the placeholder off. Rephrase.

The texts of the tray menu are in [tray.rs](../src-tauri/src/tray.rs), because the menu exists without the window. They use the words of the `status_*` keys. The title of the Finder entry is in `src-tauri/macos/<language>.lproj/ServicesMenu.strings`, because macOS reads it from the app bundle. The same titles are in `src-tauri/linux/` for the Linux file managers.

The system language is mapped to a UI language twice: `resolveLocale` in the frontend and `Locale::from_tag` in the backend. Both are tested with `language-tags.json`. Every `pt-*` is Portuguese (Brazil); Traditional Chinese falls back to English.

To add a language, extend `index.ts`, the `Language` and `Locale` enums, the tray texts, the Finder entry (also in `tauri.conf.json`), the Linux entries, `language-tags.json`, `terms.md` and the README. If Geist lacks its characters, name system fonts for it in `app.css`, as for Chinese and Japanese.

To see a language, start the browser with it as its language, or choose it in Settings. Check long texts at the minimum window size of 800 × 560.

## The fake in the browser

`npm run dev` runs every screen against `FakeDesktopAdapter`. It is on `window.__desktopFake`, for example `setSyncStatus` and `emitSyncProgress`. These act on the Account that signed in last, at first Account 1; `forAccount(2).setSyncStatus("offline")` acts on another one. `unlockKeyring(account)` plays a keyring that was locked at start. `sendFromFileManager(["C:\\Scans\\a.pdf"])` plays files sent from the file manager; a name with `missing` or `locked`, an unsupported extension or no extension (a folder) is refused.

The query of the page picks the Accounts it starts with; reloading starts them afresh:

| Query | Accounts |
|---|---|
| none | All four of the table below |
| `?accounts=one` | Only Account 1 |
| `?accounts=none` | No Account: the connect screen |

`?store` (or `&store`) plays the copy from the Microsoft Store, which has no updates in the settings.

| Id | Name | Instance | User | State |
|---|---|---|---|---|
| 1 | Anna | Paperless-AI, `paperless.example.com` | `anna` | Failed Synchronizations, one folder not available |
| 2 | Anna Muster | Paperless-ngx, `ngx.example.com` | `ngx_demo_anna` | Synchronized |
| 3 | bob | Paperless-AI, `club.example.org` | `bob` | Paused |
| 4 | bob | Paperless-ngx, `ngx2.example.com` | `ngx_demo_bob` | Signed out |

Signing out keeps the Account in the sidebar; removing it forgets its state, so the same user is a new Account afterwards. Signing in as the same user on the same address adds nothing and continues with the state the Account had: "Add account" with `paperless.example.com` and `anna` shows the message for it. Any other sign-in adds an Account and offers to copy the Watched Folders of another one. Copying from an Account on the same address asks first, because both would synchronize the same files: add `paperless.example.com` with `pai_demo_bob` and copy from Account 1. "Add folder" always picks `/home/anna/Scans` and then asks for the tag; set another folder with `setPickedFolder("/home/anna")`. "Sign in again" as another user asks what to do with that sign-in: on Account 4 with `ngx_demo_anna` it offers a new Account, and once that exists, to use it. The fake keeps each Account's state apart, and commands for an unknown id fail as in the backend.

The address entered on the connect screen picks the Instance:

| Host contains | Answer |
|---|---|
| `ngx2` | Paperless-ngx 2.16.3 (API 9) |
| `ngxold` | Paperless-ngx 2.15.3, too old once you sign in |
| any other `ngx` | Paperless-ngx 3.5.1 (API 10) |
| `badhost` | Paperless-ngx that refuses the host name |
| `switched` | Paperless-AI that switches to Companion Mode after sign-in |
| `away` (as `http://away.local`) | Paperless-AI whose status after sign-in is "HTTP refused" |
| `old`, `setup`, `missing` | Paperless-AI too old, without an archive, not found |
| `proxy` (`proxy.example.com`, `proxy-ngx.example.com`) | A proxy, until the Proxy Header `X-Proxy-Auth` has the value `demo`; `setSyncStatus("proxyRefused")` plays that it refuses later |
| `mtls` (`mtls.example.com`, `mtls-ngx.example.com`) | A server that lets in only a Client Certificate it accepts. The file dialog always answers `laptop.p12`, and the password decides what is in it: `demo` (accepted), `stranger` (refused), `expired`, `nokey`, `broken`, `unsupported`, `large`; any other is wrong. `setSyncStatus("clientCertificateExpired")` (or `…Missing`, `…Refused`) plays a later refusal |
| `appsso` | Paperless-AI 4.12 with password and single sign-on; the browser returns after four seconds. Also any IP address. `http://appsso.local` needs HTTPS for it |
| `ssoonly` | The same without password sign-in |
| `ngx-sso`, `ngx-sso2` | Paperless-ngx 3.5.1 with one or two identity providers |
| any other `sso` | Paperless-AI 4.9 without password sign-in |
| `broken` | Paperless-AI whose Account database cannot be opened after sign-in |
| anything else | Paperless-AI with the Built-in Archive |

Sign-in:

- Password: `anna` / `correct horse`, or `bob` / `correct horse` with the code `123456`. The code `000000` lets the sign-in expire.
- On a Paperless-ngx address the same names, password and code sign in as other users (`Anna Muster`, `bob`); there is no ticket, so nothing expires.
- Single sign-on signs in as `anna`. Add one of these to the host to see how it can fail, for example `appsso-denied.example.com`: `cancelled`, `denied`, `provider`, `nobrowser`, `late` (the code has expired), `notallowed` (the browser never returns). `returnFromBrowser()` plays the return at once.
- With `ngx-sso` it first shows the servers of the provider (the second one of `ngx-sso2` has two), then signs in as `Anna Muster`, and these work as well: `mfa` (asks for the code of `bob`), `tokenrefused`, `nouser`.
- API Key: `pai_demo_anna`, `pai_demo_bob`, or the global key `legacy-demo-key`.
- API Token: `ngx_demo_anna`, `ngx_demo_bob`.

## Screenshots

The README screenshots and the banner in `docs/assets/` come from the fake in the browser. After a visible change to the app, create them again:

```
pip install playwright pillow
python tools/screenshots/capture.py
```

It needs Google Chrome. The data shown is in [demo-data.js](../tools/screenshots/demo-data.js), the banner in [banner.html](../tools/screenshots/banner.html). GitHub does not take the social preview from the repository: upload the banner under Settings → General → Social preview.

## Microsoft Store package

Needs the Windows SDK:

```powershell
npx tauri build --no-bundle
./scripts/package-msix.ps1
```

This writes `src-tauri/target/msix/`: the `.msix`, and in `package/` what is in it. Without parameters the package has a test identity, so it can be installed next to the one from the Store.

To run it on Windows 10 (1903 or newer) or Windows 11, turn on the developer mode, then register the folder and start the app from the Start menu. A program started from the folder has no package identity and behaves like the installed app.

```powershell
Add-AppxPackage -Register src-tauri\target\msix\package\AppxManifest.xml
Get-AppxPackage PaperlessAiDesktop.Dev | Remove-AppxPackage   # also deletes its data
```

No test can cover what Windows does with the package. Before a submission, check:

- Next to the installed app it starts with no Account, and signing in changes nothing in the installed app.
- Settings show no updates. The log folder opens in Explorer.
- Start with the system: on after the first start, and after signing in to Windows the app is only in the tray. Turning it off works.
- Turned on or off in the Windows settings (Apps → Startup), it stays that way after the next start, and the switch in the app shows it.
- An update while the app has been running in the tray for over a minute: afterwards it runs again, in the tray. Build the package with a higher version and install it over the first one; a registered folder is not updated this way. Check it again with an update from the Store.
- The installed app, started from a packaged terminal, still shows its own Accounts.
- A single sign-on returns to the app, also with the installed app next to it.
- A Watched Folder on another drive and one on a network share synchronize.
- After removing the package, look for its entries in the Credential Manager.

## Release

1. Set the same version in `package.json`, `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`.
2. Write the release notes in `docs/releases/<version>.md`. The update dialog shows them as plain text, so use no links or bold text. They are built into `latest.json`: editing the release on GitHub later does not change what the dialog shows.
3. Push a tag `v<version>`. [release.yml](../.github/workflows/release.yml) runs the checks and builds one draft release for all systems.
4. Check that the draft has every installer and `latest.json`, then publish it. Installed apps see an update only once the release is published.

For the Microsoft Store, the run also has the artifact `microsoft-store-package`. Upload it in Partner Center after publishing the release. It is only built when these repository variables are set, with the values Partner Center shows under Product identity: `MSIX_IDENTITY_NAME`, `MSIX_PUBLISHER` (`CN=…`) and `MSIX_PUBLISHER_DISPLAY_NAME`.

Updates are signed with the secret `TAURI_SIGNING_PRIVATE_KEY`. The key has no password, so do not create `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: GitHub refuses empty secrets, and a missing one reads as the empty password.
