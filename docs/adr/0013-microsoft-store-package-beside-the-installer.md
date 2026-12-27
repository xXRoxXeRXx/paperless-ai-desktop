---
status: accepted
---

# The Microsoft Store gets an MSIX package beside the installer

The app is also distributed through the Microsoft Store, as an MSIX package for x64. The Store signs and updates it, so its users see no SmartScreen warning. The NSIS installer on GitHub stays and keeps updating itself. This replaces the non-goal "no Microsoft Store" of the first PRD.

- **One program, told apart at run time.** Installer and package contain the same `.exe`. The app is the Store copy when Windows gives it a package identity and the package contains the running program (`store_package.rs`). The identity alone is not enough: a program can inherit that of the packaged app that started it. No build option can be wrong.
- **The Store copy does not update itself.** It never asks GitHub, and the settings show no updates. When Windows closes the app to update the package, it is asked to start it again in the tray (`RegisterApplicationRestart`).
- **The two copies share nothing.** Windows lets a packaged app change files in `AppData` that exist already, and the Credential Manager is shared as well. With the same names, both would work on one `app.db` and overwrite each other's `account-<id>`. The Store copy therefore adds `.store` to the app identifier, which names its folders and the lock for the one running copy, and has a keyring service of its own.
- **Windows features come from the manifest, not from the registry.** What a packaged app writes to the registry is invisible to Windows. Start with the system is a startup task of the package, and the URL scheme of the single sign-on (ADR-0011) is declared in the manifest.
- **The package version is the app version with the first number raised by one**: 0.7.0 is 1.7.0.0. The Store refuses a 0 there, and the rule still holds after 1.0.0.

## Considered Options

- **The NSIS installer in the Store.** It needs a code-signing certificate of our own, and the Store does not update it. Rejected.
- **A build option for the Store, as in Lymic.** Needs a second build, and a wrong option would be noticed only by users. Rejected.
- **Taking over the Accounts of the installed app.** Both copies would then synchronize the same folders with the same API Keys, and signing out in one would revoke the key of the other. Rejected.

## Consequences

- Changing from the installer to the Store means signing in and adding the Watched Folders again. With both copies running, both synchronize; the same file is then a Duplicate for the second one.
- Uninstalling the Store copy deletes its databases and logs. What happens to its entries in the Credential Manager still has to be checked.
- The Store copy has no "Send to" entry in Explorer: the installer creates that one, and a packaged app cannot write to the folder. An entry of the package needs a COM component and can follow later.
- When the user turned the start with the system off in the Windows settings, the app cannot turn it on again. The setting then cannot be saved.
- The Windows settings always list the startup task. What the user chose there wins: the app takes it over as its own setting at the next start.
- Microsoft describes this restart for packages updated outside the Store, not for updates from the Store. It has to be checked with one. Windows never restarts an app that ran for less than 60 seconds.
- When the startup task starts the app while it already runs, its window opens: the second copy cannot tell the first one why it was started.
- The package cannot bring WebView2. Windows 11 and an up-to-date Windows 10 have it.
- With both copies installed, Windows decides which one a browser returns to after a single sign-on.
