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
The one sign-in of the client: an Instance together with the API Key or API Token of one user there. The client holds exactly one Account at a time.
_Avoid_: Profile, login, connection

**API Key**:
A personal, revocable credential issued by a Paperless-AI Instance that authorises the client to act with a limited set of permissions.
_Avoid_: Token, password

**API Token**:
The credential of a Paperless-ngx Instance that authorises the client to act with all permissions of the user it belongs to.
_Avoid_: API Key, auth token, password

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

**Linked Document**:
The Document a Local File was brought into by Synchronization; for a Duplicate, the Document that already held its content. A Local File that changes keeps its Linked Document, even when the Instance already holds the new content in another Document. The client remembers this link for every synchronized Local File.
_Avoid_: Remote file, uploaded document, server copy

**Document Version**:
One of the successive files of a single Document. A Local File that changes after Synchronization becomes a new Document Version of its Linked Document. A Paperless-ngx Instance before 3.0 has no Document Versions, so there it becomes a new Document.
_Avoid_: Revision, update, replacement

**Duplicate**:
A Local File whose content the Instance already holds as a Document. A Duplicate the client recognises is not uploaded again and counts as synchronized.
_Avoid_: already-uploaded file, double

**Duplicate Copy**:
The additional Document a Paperless-ngx Instance keeps when an upload turns out to be a Duplicate. The client points it out to the user and never deletes it.
_Avoid_: Second document, duplicate document

**Processing Status**:
Whether an uploaded Document is still pending, processed, failed or skipped by the AI processing of a Paperless-AI Instance. A Paperless-ngx Instance reports none.
_Avoid_: Upload state, OCR state, sync state

## Synchronization

**Watched Folder**:
A configured local directory whose Local Files the client discovers and keeps under observation. The user may configure several.
_Avoid_: Sync folder, source folder, consume folder, inbox

**Synchronization**:
The one-way process of discovering Local Files in Watched Folders and bringing each into the Instance as a Document, unless it is a Duplicate. Synchronization never changes, moves or deletes Local Files.
_Avoid_: Backup, mirror, two-way sync, import

**Queued Synchronization**:
Synchronization work retained by the client so that it can pause, resume and recover without losing the outcome required for a Local File.
_Avoid_: Upload queue, job queue

**Failed Synchronization**:
A Local File whose required Synchronization outcome was not reached and is available for retry.
_Avoid_: Failed upload, upload error
