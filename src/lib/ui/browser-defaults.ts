// What the web view does on its own and a desktop app must not: its context menu with entries such
// as "Reload" or "Print", and the shortcuts that reload the user interface in the middle of a step.

/** Whether the keys reload the page: F5 and Ctrl+R or Cmd+R, also with Shift. */
function isReload(event: KeyboardEvent): boolean {
  if (event.key === "F5" || event.key === "BrowserRefresh") return true;
  // Alt: AltGr arrives as Ctrl+Alt on Windows and types a character.
  if (!(event.ctrlKey || event.metaKey) || event.altKey) return false;
  // A layout without Latin letters reports its own letter; there the position of the key counts.
  return /^[a-z]$/i.test(event.key) ? event.key.toLowerCase() === "r" : event.code === "KeyR";
}

// Also in text fields: WebView2 offers "Import passwords" there. Cut, copy and paste stay on the keyboard.
function onContextMenu(event: Event): void {
  event.preventDefault();
}

function onKeyDown(event: KeyboardEvent): void {
  if (isReload(event)) event.preventDefault();
}

/** Turns the context menu and the reload shortcuts off in the whole window. Returns what turns them on again. */
export function suppressBrowserDefaults(): () => void {
  // While capturing, so that no component can stop the event before it gets here.
  window.addEventListener("contextmenu", onContextMenu, { capture: true });
  window.addEventListener("keydown", onKeyDown, { capture: true });
  return () => {
    window.removeEventListener("contextmenu", onContextMenu, { capture: true });
    window.removeEventListener("keydown", onKeyDown, { capture: true });
  };
}
