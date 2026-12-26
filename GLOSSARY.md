# Paperless-AI Desktop

A desktop client (Windows, macOS, Linux) that brings local documents into a user's Paperless-AI or Paperless-ngx archive through one-way Synchronization from Watched Folders.

## Instance and access

**Instance**:
One self-hosted archive server that the client connects to, identified by its URL: either a Paperless-AI Instance or a Paperless-ngx Instance.
_Avoid_: Server, backend, host

**Paperless-AI Instance**:
An Instance running Paperless-AI in the Built-in Archive.
_Avoid_: AI server

**Paperless-ngx Instance**:
An Instance running Paperless-ngx, which the client talks to directly, whether or not Paperless-AI works on top of it.
_Avoid_: ngx server, Companion Mode

**Built-in Archive**:
The Paperless-AI operating mode in which Paperless-AI stores the Documents itself. It is the only mode in which the client connects to Paperless-AI.
_Avoid_: Native mode, standalone mode

**Companion Mode**:
The Paperless-AI operating mode in which the Documents live in a separate Paperless-ngx system and Paperless-AI acts on top of it. The client does not connect to Paperless-AI in this mode; the user connects to the Paperless-ngx Instance behind it instead.
_Avoid_: ngx mode, sidecar mode

**Account**:
A sign-in of the client: one user of one Instance, together with that user's API Key or API Token. The client can hold several Accounts, on the same or on different Instances, but each user of an Instance only once. Synchronization runs for every Account at the same time and independently of the others.
_Avoid_: Profile, login, connection, multi-user

**Account Name**:
The name the user gives an Account to tell it apart from the others, such as "Private" or "Company". It exists only in the client and starts as the user's display name on the Instance.
_Avoid_: Label, alias, username

**Sign-out**:
Ending an Account's access to its Instance while the client keeps the Account with its Watched Folders and Synchronization history. Signing in again as the same user continues where it stopped.
_Avoid_: Removing an Account, disconnect

**Account Removal**:
Making the client forget an Account altogether: its credentials, Watched Folders and Synchronization history. Local Files and Documents stay untouched.
_Avoid_: Sign-out, deleting an Account

**API Key**:
A personal, revocable credential issued by a Paperless-AI Instance that authorises the client to act with a limited set of permissions.
_Avoid_: Token, password

**API Token**:
The credential of a Paperless-ngx Instance that authorises the client to act with all permissions of the user it belongs to.
_Avoid_: API Key, auth token, password

**Single Sign-on**:
Signing in to an Instance through the user's identity provider in the system browser instead of with a password. On an Instance that offers it to apps, the client gets its API Key or API Token this way.
_Avoid_: OIDC login, SSO login, social login

**Proxy Header**:
A request header the user enters for an Account, sent with every request to its Instance so that a reverse proxy in front of the Instance (such as Authelia or Cloudflare Access) lets the client through. The Instance itself does not need it.
_Avoid_: Custom header, extra header, proxy auth

**Client Certificate**:
A certificate with its private key that the user chooses for an Account. The client presents it in every TLS handshake with the Instance, because a server in front of the Instance lets in only devices with a certificate it accepts (mutual TLS). The Instance itself does not need it.
_Avoid_: Device certificate, user certificate, mTLS key

## Documents

**Document**:
A single archived file together with its extracted text and metadata, held by the Instance.
_Avoid_: File, scan, item, asset

**Library**:
A named collection of Documents on a Paperless-AI Instance; every user has a default Library, which receives the Documents Synchronization brings in. A Paperless-ngx Instance has no Libraries.
_Avoid_: Folder, collection, workspace

**Local File**:
A supported file in a Watched Folder, eligible to become a Document.
_Avoid_: Document (before it is archived), scan, upload file

**Sent File**:
A supported file the user sends to one Account from the file manager, without a Watched Folder. It goes through the same Queued Synchronization as a Local File, but the client does not watch it: later changes do nothing until the user sends it again. A file that a Watched Folder of the Account already covers stays a Local File when it is sent.
_Avoid_: Shared file, one-off upload, manual upload

**Linked Document**:
The Document a Local File was brought into by Synchronization; for a Duplicate, the Document that already held its content. A Local File that changes keeps its Linked Document, even when the Instance already holds the new content in another Document. The client remembers this link for every synchronized Local File.
_Avoid_: Remote file, uploaded document, server copy

**Document Version**:
One of the successive files of a single Document. A Local File that changes after Synchronization becomes a new Document Version of its Linked Document. A Paperless-ngx Instance before 3.0 has no Document Versions, so there it becomes a new Document.
_Avoid_: Revision, update, replacement

**Duplicate**:
A Local File or Sent File whose content the Instance already holds as a Document. A Duplicate the client recognises is not uploaded again and counts as synchronized.
_Avoid_: already-uploaded file, double

**Duplicate Copy**:
The additional Document a Paperless-ngx Instance keeps when an upload turns out to be a Duplicate. The client points it out to the user and never deletes it.
_Avoid_: Second document, duplicate document

**Processing Status**:
Whether an uploaded Document is still pending, processed, failed or skipped by the AI processing of a Paperless-AI Instance. A Paperless-ngx Instance reports none.
_Avoid_: Upload state, OCR state, sync state

## Synchronization

**Watched Folder**:
A local directory configured for one Account, whose Local Files the client discovers and keeps under observation. An Account may have several. The same directory can be a Watched Folder of several Accounts; each then brings its files into its own Instance independently.
_Avoid_: Sync folder, source folder, consume folder, inbox

**Synchronization**:
The one-way process of discovering Local Files in Watched Folders and bringing each into the Instance as a Document, unless it is a Duplicate. Sent Files are brought in the same way. Synchronization never changes, moves or deletes files on disk.
_Avoid_: Backup, mirror, two-way sync, import

**Queued Synchronization**:
Synchronization work retained by the client so that it can pause, resume and recover without losing the outcome required for a Local File or Sent File.
_Avoid_: Upload queue, job queue

**Failed Synchronization**:
A Local File or Sent File whose required Synchronization outcome was not reached and is available for retry.
_Avoid_: Failed upload, upload error
