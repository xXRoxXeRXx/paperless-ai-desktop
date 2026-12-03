# Tauri + Rust + SvelteKit, modelled on Lymic rather than sharing Flutter code with the mobile app

The client is a new Tauri 2 app (Rust backend, SvelteKit UI), adopting Lymic's proven sync building blocks: file watcher, durable SQLite queue with pause/resume and crash recovery, tray, autostart, signed updater, and the three-OS packaging pipeline. We rejected Flutter desktop despite the mobile app being Flutter: sharing its Dart API layer would save little (the client needs only a handful of endpoints), while tray, watcher, autostart, updater and packaging — the hard part of a sync client — would have to be built from scratch. From the mobile app we reuse the API contract, glossary and wording, not code.

## Consequences

Unlike Lymic, where the sync processor imports the Immich client directly, the Instance client sits behind an interface, so the sync core stays testable without a server.
