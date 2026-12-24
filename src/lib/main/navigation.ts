import Info from "lucide-svelte/icons/info";
import Settings from "lucide-svelte/icons/settings";
import type { AppPage } from "../app/app-controller.svelte";

/** The pages of an Account. */
export type AccountPage = "sync" | "activity" | "details";

/** The pages of an Account in display order; `label` is a locale key. */
export const ACCOUNT_PAGES: { page: AccountPage; label: string }[] = [
  { page: "sync", label: "nav_sync" },
  { page: "activity", label: "nav_activity" },
  { page: "details", label: "nav_account" },
];

/** The pages of the app itself, below the Accounts in the sidebar; `label` is also the page title. */
export const APP_PAGES: { page: Exclude<AppPage, "account">; label: string; icon: typeof Settings }[] = [
  { page: "settings", label: "nav_settings", icon: Settings },
  { page: "info", label: "nav_info", icon: Info },
];
