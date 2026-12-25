# PRD: Multiple Accounts

## 1. Introduction

The app holds exactly one Account today. Someone who uses a private Paperless-AI and a company Paperless-ngx, or two users on one Instance, has to sign out and reset the sync history to switch.

This PRD lets one person use **several Accounts at the same time**, in any mix of Paperless-AI Instances and Paperless-ngx Instances. Every Account synchronizes in the background, independently of the others, and has its own tab in the sidebar.

The app has not been released yet. There is **no migration**: databases and keyring entries of earlier builds are ignored, and the schema starts fresh.

**Read first:**

- [GLOSSARY.md](../../GLOSSARY.md): Account, Account Name, Sign-out, Account Removal, Watched Folder, Duplicate, Duplicate Copy.
- [ADR-0006](../adr/0006-one-database-file-per-account.md): one database file per Account.
- [desktop-sync-client-v1.md](desktop-sync-client-v1.md) and [paperless-ngx-instance.md](paperless-ngx-instance.md): everything not mentioned here stays as specified there. This PRD replaces v1 US-008 (switching Accounts and the reset question), v1 FR-3 and the "one Account" non-goals of both.

## 2. Goals

- A user can run a Paperless-AI Account and a Paperless-ngx Account side by side, and both synchronize without switching.
- No Local File ever reaches an Instance other than that of the Account its Watched Folder belongs to.
- A problem with one Account (offline, sign-in required, paused) never delays another.
- The state of every Account is visible at all times, whichever tab is open.

## 3. Decisions

| Topic | Decision |
|---|---|
| Who it is for | One person with several Accounts. Separate people use separate operating system users. |
| Identity | Kind of Instance, Instance URL and user id. The same user on the same Instance exists only once. Two users on one Instance are two Accounts. |
| Watched Folders | Each Account has its own list. The same directory may be in the lists of several Accounts, and its files then reach each Instance. |
| Navigation | Accounts are vertical tabs in the sidebar. |
| Pause | Per Account. The tray pauses or resumes all of them. |
| Upload parallelism | One app setting, applied to each Account separately. |
| Storage | One database file per Account, plus an app database. |

## 4. User Stories

### Foundation

#### US-001: App database and Account databases
**Description:** As a developer, I need the state of each Account in its own file, so that Accounts cannot mix.

**Acceptance Criteria:**
- [ ] `app.db` in the app data directory holds the Account list and the app settings (language, theme, accent, start with system, updates, upload parallelism).
- [ ] The Account list stores: id, kind, Instance URL, user id, display name, Account Name, time added. Kind, Instance URL and user id are unique together. Ids are never reused.
- [ ] `accounts/<id>.db` holds Watched Folders, Local Files, Activity, remote checksums, `sync_state` and the Instance settings (kind, version, API version, archive mode, Office documents, Tika).
- [ ] The two schemas have separate migration directories, each starting with one clean initial migration. The existing ten migrations and the `account_binding` table are gone.
- [ ] Nothing reads the old `paperless-ai-desktop.db`, and nothing deletes it.
- [ ] An Account database that cannot be opened is logged and shown on that Account's tab. The app and the other Accounts start normally.

#### US-002: Credentials per Account
**Description:** As a user, I want each Account's API Key or API Token kept in the OS keyring.

**Acceptance Criteria:**
- [ ] The keyring holds one entry per Account (service `paperless-ai-desktop`, entry `account-<id>`).
- [ ] `CredentialStore` loads, saves and deletes by Account id.
- [ ] A missing or unreadable entry makes only that Account signed out.

#### US-003: One Synchronization per Account
**Description:** As a user, I want all Accounts to synchronize at the same time without affecting each other.

**Acceptance Criteria:**
- [ ] Each Account has its own database pool, Instance session, sync engine, scan requests, folder watching and remote checksum index. They start with the app or when the Account is added, and stop at Account Removal.
- [ ] Code working for one Account receives only that Account's parts. It never looks up "the current Account".
- [ ] The upload parallelism (1 to 8, default 3) limits each Account separately. The limit of parallel hashes stays shared by the whole app.
- [ ] Tests with two `FakeInstance`s (Paperless-AI and Paperless-ngx) running at once show that:
  - each Document arrives only at the Instance of its Watched Folder's Account;
  - a directory watched by both Accounts reaches both Instances, each with its own Linked Document;
  - one Instance offline, answering 401 or paused does not stop the other.

#### US-004: Commands and events name the Account
**Description:** As a developer, I need every per-Account call and event to say which Account it belongs to.

**Acceptance Criteria:**
- [ ] Every command for Watched Folders, Synchronization, problems, Activity, Instance info and Tika takes the Account id. An unknown id is an error, never a fallback to another Account.
- [ ] The events `sync-status`, `sync-progress` and `watched-folders-changed` carry the Account id.
- [ ] The desktop adapter offers the per-Account ports for a given Account, so controllers do not pass ids around.
- [ ] The fake adapter starts with several demo Accounts: both kinds, one with Failed Synchronizations, one paused, one signed out. One Account and no Account can also be selected. `docs/development.md` explains how.

### Accounts

#### US-005: Add an Account
**Description:** As a user, I want to add another Account without losing the ones I have.

**Acceptance Criteria:**
- [ ] "Add account" in the sidebar opens the existing connect and sign-in flow. With at least one Account it can be cancelled.
- [ ] Without any Account, the app shows the connect screen as today.
- [ ] After sign-in the user can change the Account Name, which starts as the display name. An empty name falls back to the display name.
- [ ] If other Accounts have Watched Folders, the user can copy the folder list of one of them, including tags and Exclusion Patterns. Nothing is preselected, and the step can be skipped. Afterwards the two lists are independent.
- [ ] Synchronization of the new Account starts after these steps, and its tab opens.
- [ ] Signing in as a user who is already an Account adds nothing: the app replaces that Account's credentials, opens its tab and says so. A replaced API Key is revoked (best effort) unless it is the same key.
- [ ] The dialog "This is a different account. Reset the sync history …" and its command are gone.
- [ ] Verify in the browser.

#### US-006: Sign out and sign in again
**Description:** As a user, I want to sign out of one Account and continue later where it stopped.

**Acceptance Criteria:**
- [ ] Sign-out stops this Account's Synchronization, revokes the API Key (Paperless-AI, best effort) and deletes the keyring entry. For Paperless-ngx the existing note about the API Token still being valid stays.
- [ ] The tab stays and shows "Sign-in required". Watched Folders, history and Activity stay.
- [ ] "Sign in again" on that tab opens the sign-in for the Account's Instance. The address is shown but cannot be changed.
- [ ] Signing in as the same user continues with the kept state.
- [ ] Signing in as a different user never touches this Account's state. The app says who signed in and offers to add that user as a new Account, or to use the existing Account if there is one. If the user declines, the newly issued API Key is revoked, but never a key that an Account still uses.
- [ ] Verify in the browser.

#### US-007: Remove an Account
**Description:** As a user, I want the app to forget an Account I no longer need.

**Acceptance Criteria:**
- [ ] "Remove account" asks for confirmation. The dialog names the Account and says that its Watched Folders and sync history are forgotten, and that the files on the computer and the Documents on the Instance stay.
- [ ] For Paperless-ngx the dialog also says that the API Token stays valid.
- [ ] Removal stops the Account's Synchronization, revokes the API Key (Paperless-AI, best effort, also works offline), then deletes the keyring entry, the Account list entry and the database file with its `-wal` and `-shm` files.
- [ ] If the app stops halfway, the next start deletes Account database files that have no entry in the Account list.
- [ ] The neighbouring tab opens. After the last Account, the connect screen opens.
- [ ] Verify in the browser.

#### US-008: Rename an Account
**Description:** As a user, I want to name my Accounts, so I can tell them apart.

**Acceptance Criteria:**
- [ ] The Account Name can be changed on the Account page. The sidebar and tray follow at once.
- [ ] Two Accounts may have the same name; the host is shown below it.
- [ ] Verify in the browser.

### User interface

#### US-009: Accounts in the sidebar
**Description:** As a user, I want a tab for each Account, so each one is easy to follow and I still notice problems in the others.

```
┌────────────────────┬──────────────────────────────────────┐
│ ACCOUNTS           │ Private                              │
│ ● Private          │ [Synchronization] [Activity] [Account]
│   paperless.home   │                                      │
│ ▲ Company       3  │  Status, problems and                │
│   dms.example.com  │  Watched Folders of this             │
│ ○ Club             │  Account only                        │
│   docs.example.org │                                      │
│ + Add account      │                                      │
│                    │                                      │
│ Settings           │                                      │
│ Info               │                                      │
└────────────────────┴──────────────────────────────────────┘
```

**Acceptance Criteria:**
- [ ] The sidebar lists the Accounts in the order they were added, each with Account Name, host, a status symbol and the number of Failed Synchronizations if there are any.
- [ ] The status symbol differs by shape as well as colour and has a text for screen readers.
- [ ] An Account has three pages: Synchronization (status, problems, Watched Folders), Activity, and Account (name, user, Instance, archive, Tika, Sign-out, Account Removal).
- [ ] Settings and Info belong to the app. The button for the log folder moves from Logs to Info, and the Logs entry in the sidebar is gone.
- [ ] Switching tabs keeps running progress and does not show data of the previous Account, not even briefly.
- [ ] The list scrolls with many Accounts; Settings and Info stay reachable. Long names are truncated and shown in full in a tooltip.
- [ ] The app starts on the first Account.
- [ ] The upload parallelism hint says that the number applies to each Account.
- [ ] A Paperless-AI Account that switched to Companion Mode offers "Add Paperless-ngx account", where its folder list can be copied (US-005).
- [ ] Verify in the browser.

#### US-010: The same directory in two Accounts of one Instance
**Description:** As a user, I want to know what happens when two Accounts of the same Instance watch the same files.

**Acceptance Criteria:**
- [ ] Within one Account, overlapping Watched Folders are refused as today. Across Accounts they are allowed.
- [ ] When a new or copied Watched Folder is the same as, inside of, or contains one of another Account with the same kind and Instance URL, the app explains before adding it: the files may be recognised as Duplicates of Documents this user cannot open, or be kept twice. The user can add it anyway or cancel.
- [ ] Accounts on different Instances get no such message.
- [ ] Verify in the browser.

#### US-011: Pause and tray
**Description:** As a user, I want to pause one Account in the window, or all of them from the tray.

**Acceptance Criteria:**
- [ ] Pause and Resume on the Synchronization page affect only that Account and survive a restart.
- [ ] The tray offers "Pause all" while at least one signed-in Account is not paused, otherwise "Resume all". "Resume all" also resumes Accounts paused one by one.
- [ ] The tray icon shows the most urgent state: problem, then synchronizing, then synchronized. It shows paused only when all signed-in Accounts are paused. A signed-out Account counts as a problem.
- [ ] With a problem, the status line names the Account, for example "Company: Sign-in required". With problems in several Accounts it gives their number.
- [ ] Progress counts are added up over all Accounts.
- [ ] Before an update installs, all Accounts are paused and their running uploads finish. Afterwards, or when the update is cancelled, only those that were running resume.
- [ ] Starting with the system stays hidden in the tray when at least one Account is signed in.
- [ ] Unit tests cover how several states combine into one.

#### US-012: Documentation and wording
**Description:** As a user, I want the README to explain several Accounts.

**Acceptance Criteria:**
- [ ] `src/lib/i18n/terms.md` lists the German words for Account Name ("Kontoname"), Sign-out ("Abmelden") and Account Removal ("Konto entfernen").
- [ ] The README describes several Accounts, the same directory in two Accounts, and Sign-out versus Account Removal. Its section on Companion Mode no longer mentions the reset.
- [ ] `CLAUDE.md` points to this PRD, and `docs/development.md` matches the new database files.

## 5. Functional Requirements

- FR-1: The app holds any number of Accounts, each identified by kind of Instance, Instance URL and user id.
- FR-2: A Watched Folder belongs to exactly one Account, and its Local Files are sent only to that Account's Instance.
- FR-3: All signed-in Accounts that are not paused synchronize at the same time and independently.
- FR-4: For each Account the app talks to exactly one API (ADR-0001, ADR-0004).
- FR-5: Synchronization history never passes from one Account to another. Copying a folder list copies only paths, tags and Exclusion Patterns.
- FR-6: Sign-out keeps the Account's local state; Account Removal deletes it. Neither changes Local Files or Documents.
- FR-7: API Keys and API Tokens are stored only in the OS keyring and never logged.
- FR-8: Log lines about Synchronization name the Account by its id, not by user name or credentials.

## 6. Non-Goals

- No profiles, permissions or privacy between several people using the same operating system user.
- No page that shows all Accounts together.
- No sorting or colouring of tabs.
- No moving of Watched Folders between Accounts.
- No changing the address of an Account. A different address is a different Account, even if it leads to the same server.
- No separate upload parallelism per Account.
- No coordination between Accounts on the same Instance, beyond the message in US-010.
- No migration from earlier builds.

## 7. Technical Considerations

- **Order of work:** US-001 to US-004 first. They change the backend while the window can still show a single Account. US-005 to US-011 build on them.
- **Reading a file twice:** a directory in two Accounts is watched and hashed once per Account. This is accepted for the sake of isolation; the shared hash limit keeps the load on the disk bounded.
- **Total load:** three Accounts with parallelism 3 can run nine uploads at once. The hint in Settings mentions it.
- **Same Instance, two users:** on Paperless-ngx 2.x the second upload of the same content is rejected as a Duplicate. From 3.0 a Duplicate Copy can appear when both Accounts upload before either lookup finds the Document. A Built-in Archive compares only within a Library (checked in the source of 4.9.0 and 4.12.0): when both users upload to the same Library, the second upload is a Duplicate of a Document both can open; otherwise, or when the Library allows duplicates, the file is kept twice. So the message of US-010 mentions Documents this user cannot open only for Paperless-ngx.

## 8. Success Metrics

- Two Accounts with 200 files each, synchronized at the same time against two fakes, end with exactly 200 Documents on each and none on the wrong one.
- With one Instance unreachable, the other Account finishes its first Synchronization as fast as it does alone.
- Adding a second Account that takes over the folder list of the first takes under two minutes.

## 9. Open Questions

None.
