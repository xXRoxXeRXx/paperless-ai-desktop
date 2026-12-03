# German UI words for the glossary terms

The German UI uses exactly these words for the terms in [GLOSSARY.md](../../../GLOSSARY.md). Where the Paperless-AI mobile app (`lib/l10n/app_de.arb`) already has a word, it is taken from there so both apps speak alike. The German copy addresses the user with "du", as the mobile app does.

| Glossary term | German UI word | Notes |
|---|---|---|
| Instance | Instanz | Mobile app. "Paperless-AI-Instanz" where the product needs naming. Not "Server". |
| Built-in Archive | Integriertes Archiv | Mobile app (`archiveModeBuiltIn`). |
| Companion Mode | Companion-Modus | Mobile app (`archiveModeCompanion`). |
| Account | Konto | Mobile app. |
| API Key | API-Schlüssel | Mobile app. Not "Token". |
| Document | Dokument | Mobile app. Plural "Dokumente". |
| Library | Bibliothek | Mobile app. |
| Local File | Lokale Datei | Plural "lokale Dateien"; lower-case "lokale" inside a sentence. |
| Linked Document | Verknüpftes Dokument | |
| Document Version | Dokumentversion | Plural "Dokumentversionen". |
| Duplicate | Duplikat | Plural "Duplikate". |
| Processing Status | Verarbeitungsstatus | Mobile app. States: ausstehend, verarbeitet, fehlgeschlagen, übersprungen. |
| Watched Folder | Überwachter Ordner | Plural "überwachte Ordner"; lower-case "überwachte" inside a sentence. |
| Synchronization | Synchronisierung | Verb "synchronisieren". Not "Backup" or "Import". |
| Queued Synchronization | Ausstehende Synchronisierung | Plural "ausstehende Synchronisierungen". Not "Warteschlange" in UI copy. |
| Failed Synchronization | Fehlgeschlagene Synchronisierung | Plural "fehlgeschlagene Synchronisierungen". Not "Upload-Fehler". |

## Capitalisation

- English copy writes glossary terms in lower case inside a sentence ("your watched folders") and capitalises them only where a sentence, heading or button label starts. The capitalised form is for code, docs and commits.
- German copy follows normal German grammar: nouns capitalised, adjectives such as "lokale" and "überwachte" lower case inside a sentence.
