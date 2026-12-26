# UI words for the glossary terms

The UI uses exactly these words for the terms in [GLOSSARY.md](../../../GLOSSARY.md). Where the Paperless-AI mobile app already has a word ([its table](https://github.com/xXRoxXeRXx/paperless-ai-app/blob/main/docs/translations.md)), it is taken from there so both apps speak alike. "Paperless-AI" and "Paperless-ngx" are product names and stay as they are in every language.

## Form of address

As in the mobile app:

| Language | Address |
|---|---|
| German | Informal ("du") |
| French | Formal ("vous") |
| Spanish | Informal ("tú") |
| Italian | Informal ("tu") |
| Dutch | Informal ("je") |
| Polish | Imperative / "Ty" |
| Portuguese (Brazil) | "você" |
| Chinese (Simplified) | "您" / direct imperatives |
| Japanese | Polite ("です/ます") |

## Labels of the Instance

A text that sends the user to a menu quotes the label the user sees there:

- The web interface of Paperless-AI has only English and German and shows English to everyone else. So "Settings → API keys" stays English in every language but German.
- Paperless-ngx is translated. Take "My Profile" and "API Auth Token" from its `src-ui/src/locale/messages.<language>.xlf`, even where our own word differs (Chinese: “帐户信息”, “API 认证字符串”).

## German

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
| Single Sign-on | Single Sign-on | Mobile app. Without article: "mit Single Sign-on". The label in Paperless-AI says "per Single Sign-on". |
| Proxy Header | Proxy-Header | Mobile app. Masculine: "der Header"; plural "Proxy-Header". |
| Client Certificate | Client-Zertifikat | Mobile app. Neuter; plural "Client-Zertifikate". |
| Document | Dokument | Mobile app. Plural "Dokumente". |
| Library | Bibliothek | Mobile app. |
| Local File | Lokale Datei | Plural "lokale Dateien"; lower-case "lokale" inside a sentence. |
| Sent File | Gesendete Datei | UI copy mostly just says "Datei" with the verb "senden". Not "geteilte Datei". |
| Linked Document | Verknüpftes Dokument | |
| Document Version | Dokumentversion | Plural "Dokumentversionen". |
| Duplicate | Duplikat | Plural "Duplikate". |
| Duplicate Copy | Kopie | In context: "Paperless-ngx hat eine Kopie behalten (#…)". Not "Duplikat" (that is the Local File's state) and not "zweites Dokument". |
| Processing Status | Verarbeitungsstatus | Mobile app. States: ausstehend, verarbeitet, fehlgeschlagen, übersprungen. |
| Watched Folder | Überwachter Ordner | Plural "überwachte Ordner"; lower-case "überwachte" inside a sentence. |
| Tag | Tag | Mobile app. Masculine: "der Tag"; plural "Tags". Not "Schlagwort". |
| Synchronization | Synchronisierung | Verb "synchronisieren". Not "Backup" or "Import". |
| Queued Synchronization | Ausstehende Synchronisierung | Plural "ausstehende Synchronisierungen". Not "Warteschlange" in UI copy. |
| Failed Synchronization | Fehlgeschlagene Synchronisierung | Plural "fehlgeschlagene Synchronisierungen". Not "Upload-Fehler". |

## Other languages

| Glossary term | French | Spanish | Italian | Dutch | Polish | Portuguese (Brazil) | Chinese (Simplified) | Japanese |
|---|---|---|---|---|---|---|---|---|
| Instance | Instance | Instancia | Istanza | Instantie | Instancja | Instância | 实例 | インスタンス |
| Built-in Archive | Archive intégrée | Archivo integrado | Archivio integrato | Ingebouwd archief | Wbudowane archiwum | Arquivo integrado | 内置归档 | 内蔵アーカイブ |
| Account | Compte | Cuenta | Account | Account | Konto | Conta | 账号 | アカウント |
| Account Name | Nom du compte | Nombre de la cuenta | Nome dell'account | Accountnaam | Nazwa konta | Nome da conta | 账号名称 | アカウント名 |
| Sign-out | Se déconnecter | Cerrar sesión | Esci | Uitloggen | Wyloguj się | Sair | 退出登录 | サインアウト |
| Account Removal | Retirer le compte | Quitar cuenta | Rimuovi account | Account verwijderen | Usuń konto | Remover conta | 移除账号 | アカウントを削除 |
| API Key | Clé API | Clave de API | Chiave API | API-sleutel | Klucz API | Chave de API | API 密钥 | API キー |
| API Token | Jeton API | Token de API | Token API | API-token | Token API | Token de API | API 令牌 | API トークン |
| Single Sign-on | Authentification unique | Inicio de sesión único | Single Sign-On | Single sign-on | Logowanie jednokrotne (SSO) | Login único (SSO) | 单点登录 | シングルサインオン |
| Proxy Header | En-tête de proxy | Encabezado de proxy | Intestazione proxy | Proxy-header | Nagłówek proxy | Cabeçalho de proxy | 代理请求头 | プロキシヘッダー |
| Client Certificate | Certificat client | Certificado de cliente | Certificato client | Clientcertificaat | Certyfikat klienta | Certificado de cliente | 客户端证书 | クライアント証明書 |
| Document | Document | Documento | Documento | Document | Dokument | Documento | 文档 | ドキュメント |
| Library | Bibliothèque | Biblioteca | Libreria | Bibliotheek | Biblioteka | Biblioteca | 文库 | ライブラリ |
| Local File | Fichier local | Archivo local | File locale | Lokaal bestand | Lokalny plik | Arquivo local | 本地文件 | ローカルファイル |
| Sent File | Fichier envoyé | Archivo enviado | File inviato | Verstuurd bestand | Wysłany plik | Arquivo enviado | 已发送的文件 | 送信したファイル |
| Linked Document | Document lié | Documento vinculado | Documento collegato | Gekoppeld document | Powiązany dokument | Documento vinculado | 关联文档 | リンクされたドキュメント |
| Document Version | Version du document | Versión del documento | Versione del documento | Documentversie | Wersja dokumentu | Versão do documento | 文档版本 | ドキュメントバージョン |
| Duplicate | Doublon | Duplicado | Duplicato | Duplicaat | Duplikat | Duplicata | 重复文件 | 重複 |
| Duplicate Copy | Copie | Copia | Copia | Kopie | Kopia | Cópia | 副本 | コピー |
| Processing Status | État de traitement | Estado de procesamiento | Stato di elaborazione | Verwerkingsstatus | Status przetwarzania | Status de processamento | 处理状态 | 処理ステータス |
| Watched Folder | Dossier surveillé | Carpeta supervisada | Cartella monitorata | Gevolgde map | Monitorowany folder | Pasta monitorada | 监控文件夹 | 監視フォルダー |
| Exclusion Pattern | Motif d'exclusion | Patrón de exclusión | Modello di esclusione | Uitsluitingspatroon | Wzorzec wykluczenia | Padrão de exclusão | 排除规则 | 除外パターン |
| Tag | Étiquette | Etiqueta | Tag | Tag | Tag | Etiqueta | 标签 | タグ |
| Synchronization | Synchronisation | Sincronización | Sincronizzazione | Synchronisatie | Synchronizacja | Sincronização | 同步 | 同期 |
| Queued Synchronization | En attente | Pendiente | In attesa | In afwachting | Oczekujące | Pendente | 待处理 | 保留中 |
| Failed Synchronization | Synchronisation échouée | Sincronización fallida | Sincronizzazione non riuscita | Mislukte synchronisatie | Nieudana synchronizacja | Sincronização com falha | 同步失败 | 失敗した同期 |

Uploading is "envoyer", "subir", "caricare", "uploaden", "przesyłać", "enviar", "上传" and "アップロード", as in the mobile app. French puts a no-break space before `: ; ? !` and inside « ».

## Capitalisation

- English copy writes glossary terms in lower case inside a sentence ("your watched folders") and capitalises them only where a sentence, heading or button label starts. The capitalised form is for code, docs and commits.
- German copy follows normal German grammar: nouns capitalised, adjectives such as "lokale" and "überwachte" lower case inside a sentence.
