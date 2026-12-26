---
status: accepted
---

# The secrets of a connection are in an encrypted file, its key in the OS keyring

Proxy Headers and a Client Certificate belong to one Account and are secret, but do not fit into its keyring entry: the Windows Credential Manager holds 2560 bytes per entry, about 1280 characters. The client writes them to a file per Account in the app data directory, encrypted with AES-256-GCM. The random key and the name of the file are in the Account's existing keyring entry, next to the API Key or API Token.

Every save writes a new file with a new key, then points the keyring entry to it, then deletes the old file. The keyring entry is the only place that decides, so a crash leaves the old settings or the new ones.

## Considered Options

- **Split the secrets over several keyring entries.** No encryption of our own. But 256 KiB would need more than a hundred entries on Windows, and nothing replaces them all at once. Rejected.
- **A second keyring entry with a lasting key, and one file that is replaced.** The file and the entry with the API Key would change separately, so a crash between them could pair a new address with old headers. Rejected.
- **The Account database.** It is not encrypted, and backups and bug reports may contain it. Rejected.

## Consequences

- Without the keyring entry the file cannot be read. Sign-out and Account Removal delete the entry first, so a file that could not be deleted is worthless.
- A missing or damaged file, or a missing key, counts as signed out for that Account only: the user signs in again. This is also noticed while the app runs. The API Key is then not revoked, because the client does not know all it needs to reach the Instance.
- An Account without such secrets has no file, and its keyring entry is the same as in version 0.5. Entries of that version are read unchanged.
- A crash can leave a file behind that nothing can read. The next save or sign-out of that Account deletes it, and the next start deletes the files of Accounts that are not in the Account list.
- Copying the app data directory to another computer does not copy the secrets.
- The encryption comes from `aws-lc-rs`, which rustls already uses.
