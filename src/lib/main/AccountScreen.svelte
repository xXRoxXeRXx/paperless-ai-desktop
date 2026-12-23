<script lang="ts">
  import { ActivityController } from "../activity/activity-controller.svelte";
  import type { LogsController } from "../activity/logs-controller.svelte";
  import { WatchedFoldersController } from "../folders/watched-folders-controller.svelte";
  import { InstanceController } from "../instance/instance-controller.svelte";
  import { ProblemsController } from "../problems/problems-controller.svelte";
  import type { AboutController } from "../settings/about-controller.svelte";
  import type { SettingsController } from "../settings/settings-controller.svelte";
  import { SyncStatusController } from "../sync/sync-status-controller.svelte";
  import type { Account, DesktopAdapter } from "../tauri/desktop-adapter";
  import type { UpdateController } from "../update/update-controller.svelte";
  import MainScreen from "./MainScreen.svelte";

  let {
    adapter,
    account,
    logs,
    settings,
    about,
    updates,
    signingOut,
    signOutFailed,
    onSignOut,
    onSignInAgain,
  }: {
    adapter: DesktopAdapter;
    account: Account;
    logs: LogsController;
    settings: SettingsController;
    about: AboutController;
    updates: UpdateController;
    signingOut: boolean;
    signOutFailed: boolean;
    onSignOut: () => void;
    onSignInAgain: () => void;
  } = $props();

  // Everything that belongs to one Account lives as long as this screen, so the next Account never
  // shows what was read for this one, and what was started here never reaches another Account. The
  // page makes a new screen for another Account.
  // svelte-ignore state_referenced_locally
  const ports = adapter.forAccount(account.id);
  const folders = new WatchedFoldersController(ports);
  const instance = new InstanceController(ports);
  const syncStatus = new SyncStatusController(ports);
  // Retried files move from "failed" to "pending" in the folder counts.
  const problems = new ProblemsController(ports, () => void folders.load());
  const activity = new ActivityController(ports);
</script>

<!-- The main window of the signed-in Account. -->
<MainScreen
  {account}
  {folders}
  {instance}
  {syncStatus}
  {problems}
  {activity}
  {logs}
  {settings}
  {about}
  {updates}
  {signingOut}
  {signOutFailed}
  {onSignOut}
  {onSignInAgain}
/>
