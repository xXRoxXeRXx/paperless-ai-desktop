#!/usr/bin/env bash
# Fails unless the built app is signed with the Developer ID and notarized. Without its secrets Tauri
# only warns and builds an app that macOS keeps out of the local network (#94).
set -euo pipefail
app="src-tauri/target/universal-apple-darwin/release/bundle/macos/Paperless-AI Desktop.app"
codesign --verify --deep --strict --verbose=2 "$app"
details=$(codesign --display --verbose=2 "$app" 2>&1)
echo "$details"
grep -q "^Identifier=io.github.xxroxxerxx.paperless-ai-desktop$" <<< "$details"
grep -q "^Authority=Developer ID Application: " <<< "$details"
xcrun stapler validate "$app"
spctl --assess --type execute --verbose=2 "$app"
