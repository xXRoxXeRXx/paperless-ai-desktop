# Paperless-AI Desktop

A desktop client (Windows, macOS, Linux) for Paperless-AI that brings local documents into a user's Paperless-AI archive through one-way Synchronization from Watched Folders.

## Instance and access

**Instance**:
One self-hosted Paperless-AI server that the client connects to, identified by its URL.
_Avoid_: Server, backend, host, Paperless-ngx

**Built-in Archive**:
The Paperless-AI operating mode in which the Instance stores the Documents itself.
_Avoid_: Native mode, standalone mode

**Companion Mode**:
The Paperless-AI operating mode in which the Documents live in a separate Paperless-ngx system and the Instance acts on top of it. The client still talks only to the Instance.
_Avoid_: ngx mode, sidecar mode

**Account**:
The one sign-in of the client: an Instance together with the API Key of one user there. The client holds exactly one Account at a time.
_Avoid_: Profile, login, connection

**API Key**:
A personal, revocable credential issued by an Instance that authorises the client to act with a limited set of permissions.
_Avoid_: Token, password

## Documents

**Document**:
A single archived file together with its extracted text and metadata, held by the Instance.
_Avoid_: File, scan, item, asset

**Library**:
A named collection of Documents inside the Built-in Archive; every user has a default Library, which receives the Documents Synchronization brings in. Companion Mode has no Libraries.
_Avoid_: Folder, collection, workspace

**Local File**:
A supported file in a Watched Folder, eligible to become a Document.
_Avoid_: Document (before it is archived), scan, upload file

**Linked Document**:
The Document a Local File was brought into by Synchronization. The client remembers this link for every synchronized Local File.
_Avoid_: Remote file, uploaded document, server copy

**Document Version**:
One of the successive files of a single Document in the Built-in Archive. A Local File that changes after Synchronization becomes a new Document Version of its Linked Document; Companion Mode has no Document Versions, so there it becomes a new Document.
_Avoid_: Revision, update, replacement

**Duplicate**:
A Local File whose content the Instance already holds as a Document. A Duplicate the client recognises is not uploaded again and counts as synchronized; in Companion Mode the client cannot always recognise one.
_Avoid_: already-uploaded file, double

**Processing Status**:
Whether an uploaded Document is still pending, processed, failed or skipped by the Instance's AI processing.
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
