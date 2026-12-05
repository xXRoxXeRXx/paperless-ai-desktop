import FolderSync from "lucide-svelte/icons/folder-sync";
import Info from "lucide-svelte/icons/info";
import ScrollText from "lucide-svelte/icons/scroll-text";
import Settings from "lucide-svelte/icons/settings";

/** The views of the main window, one per sidebar entry. */
export type MainView = "sync" | "logs" | "settings" | "info";

export interface NavigationEntry {
  view: MainView;
  /** The locale key of the sidebar label, which is also the page title. */
  label: string;
  icon: typeof Settings;
}

/** The sidebar in display order, in groups: the work first, then the app itself. */
export const NAVIGATION_GROUPS: NavigationEntry[][] = [
  [
    { view: "sync", label: "nav_sync", icon: FolderSync },
    { view: "logs", label: "nav_logs", icon: ScrollText },
  ],
  [
    { view: "settings", label: "nav_settings", icon: Settings },
    { view: "info", label: "nav_info", icon: Info },
  ],
];

export function labelOf(view: MainView): string {
  return NAVIGATION_GROUPS.flat().find((entry) => entry.view === view)!.label;
}
