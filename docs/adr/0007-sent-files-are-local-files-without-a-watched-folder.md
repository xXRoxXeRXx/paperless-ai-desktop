---
status: accepted
---

# Sent Files are Local Files without a Watched Folder

A user can send single files to an Account from the file manager ([#59](https://github.com/xXRoxXeRXx/paperless-ai-desktop/issues/59)). Such a Sent File needs everything Queued Synchronization already does for a Local File: the checksum lookup before the upload, retries, the outcome of a Paperless-ngx task, recovery after a crash, Activity and the list of Failed Synchronizations. We store it as a row of `local_files` whose `watched_folder_id` is `NULL` and whose `sent_from` names the directory it was sent from, so it takes the same path through the same code.

## Considered Options

- **A table and a queue of its own.** `local_files` stays as it is. But the rules against double uploads would exist twice, and a mistake in one of them uploads a file twice. Rejected.
- **A hidden Watched Folder for each directory.** No change to the schema. But a Watched Folder is scanned and watched, must not overlap another one and appears in counts and lists; each of these would need an exception. Rejected.

## Consequences

- Nothing watches a Sent File. Changing it later does nothing, and it never becomes a Document Version: sending it again starts afresh, with the checksum lookup.
- Code that reads `local_files` must expect a row without a Watched Folder. A query that joins `watched_folders` leaves Sent Files out.
- A file that lies in a Watched Folder of the Account is not stored a second time: sending it uses its Local File. Only one that an Exclusion Pattern leaves out becomes a Sent File.
- A Sent File that is gone before its upload becomes a Failed Synchronization, because no scan would clean it up. The user can remove a failed Sent File from the list, which a Local File does not offer.
