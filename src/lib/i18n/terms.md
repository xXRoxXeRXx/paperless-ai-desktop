# German UI words for the glossary terms

The German UI uses exactly these words for the terms in [GLOSSARY.md](../../../GLOSSARY.md). Where the Paperless-AI mobile app (`lib/l10n/app_de.arb`) already has a word, it is taken from there so both apps speak alike. The German copy addresses the user with "du", as the mobile app does.

| Glossary term | German UI word | Notes |
|---|---|---|
| Instance | Instanz | Mobile app. "Paperless-AI-Instanz" where the product needs naming. Not "Server". |
| Paperless-AI Instance | Paperless-AI-Instanz | Mostly just "Paperless-AI": the product name stays as it is. |
| Paperless-ngx Instance | Paperless-ngx-Instanz | Mostly just "Paperless-ngx": the product name stays as it is in both languages. |
| Built-in Archive | Integriertes Archiv | Mobile app (`archiveModeBuiltIn`). |
| Account | Konto | Mobile app. |
| Account Name | Kontoname | Not "Benutzername" (that is the user on the Instance). |
| Sign-out | Abmelden | Verb and button label; "abgemeldet" for the state. Not "Konto entfernen". |
| Account Removal | Konto entfernen | Verb and button label. Not "Konto löschen": the user on the Instance stays. |
| API Key | API-Schlüssel | Mobile app. Not "Token". |
| API Token | API-Token | Neuter: "das API-Token". Paperless-ngx's own field is "API-Auth-Token" ("Mein Profil"). Not "API-Schlüssel". |
| Document | Dokument | Mobile app. Plural "Dokumente". |
| Library | Bibliothek | Mobile app. |
| Local File | Lokale Datei | Plural "lokale Dateien"; lower-case "lokale" inside a sentence. |
| Linked Document | Verknüpftes Dokument | |
| Document Version | Dokumentversion | Plural "Dokumentversionen". |
| Duplicate | Duplikat | Plural "Duplikate". |
| Duplicate Copy | Kopie | In context: "Paperless-ngx hat eine Kopie behalten (#…)". Not "Duplikat" (that is the Local File's state) and not "zweites Dokument". |
| Processing Status | Verarbeitungsstatus | Mobile app. States: ausstehend, verarbeitet, fehlgeschlagen, übersprungen. |
| Watched Folder | Überwachter Ordner | Plural "überwachte Ordner"; lower-case "überwachte" inside a sentence. |
| Synchronization | Synchronisierung | Verb "synchronisieren". Not "Backup" or "Import". |
| Queued Synchronization | Ausstehende Synchronisierung | Plural "ausstehende Synchronisierungen". Not "Warteschlange" in UI copy. |
| Failed Synchronization | Fehlgeschlagene Synchronisierung | Plural "fehlgeschlagene Synchronisierungen". Not "Upload-Fehler". |

## Capitalisation

- English copy writes glossary terms in lower case inside a sentence ("your watched folders") and capitalises them only where a sentence, heading or button label starts. The capitalised form is for code, docs and commits.
- German copy follows normal German grammar: nouns capitalised, adjectives such as "lokale" and "überwachte" lower case inside a sentence.
