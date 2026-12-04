<script lang="ts">
  import { onMount } from "svelte";
  import { ActivityController } from "#lib/activity/activity-controller.svelte.ts";
  import AccountChangeDialog from "#lib/app/AccountChangeDialog.svelte";
  import { AppController } from "#lib/app/app-controller.svelte.ts";
  import ConnectScreen from "#lib/connect/ConnectScreen.svelte";
  import { ConnectController } from "#lib/connect/connect-controller.svelte.ts";
  import { SignInController } from "#lib/connect/sign-in-controller.svelte.ts";
  import { WatchedFoldersController } from "#lib/folders/watched-folders-controller.svelte.ts";
  import MainScreen from "#lib/main/MainScreen.svelte";
  import { ProblemsController } from "#lib/problems/problems-controller.svelte.ts";
  import { AboutController } from "#lib/settings/about-controller.svelte.ts";
  import SettingsScreen from "#lib/settings/SettingsScreen.svelte";
  import { SettingsController } from "#lib/settings/settings-controller.svelte.ts";
  import { SyncStatusController } from "#lib/sync/sync-status-controller.svelte.ts";
  import { desktopAdapter } from "#lib/tauri/desktop-adapter.ts";

  const app = new AppController(desktopAdapter);
  const connect = new ConnectController(desktopAdapter);
  const signIn = new SignInController(desktopAdapter, (status) => app.apply(status));
  const folders = new WatchedFoldersController(desktopAdapter);
  const syncStatus = new SyncStatusController(desktopAdapter);
  // Retried files move from "failed" to "pending" in the folder counts.
  const problems = new ProblemsController(desktopAdapter, () => void folders.load());
  const activity = new ActivityController(desktopAdapter);
  const settings = new SettingsController(desktopAdapter);
  const about = new AboutController(desktopAdapter);
  let settingsOpen = $state(false);

  onMount(() => {
    // Language, theme and accent apply before the first screen shows, also on the connect screen.
    void settings.load();
    const stopThemeWatch = settings.watchSystemTheme();
    void app.load();
    void signIn.load();
    return stopThemeWatch;
  });
</script>

{#if app.view === "main" && app.account && settingsOpen}
  <SettingsScreen
    controller={settings}
    {about}
    account={app.account}
    signingOut={app.signingOut}
    onSignOut={async () => {
      await app.signOut();
      settingsOpen = false;
    }}
    onBack={() => (settingsOpen = false)}
  />
{:else if app.view === "main" && app.account}
  <MainScreen
    account={app.account}
    {folders}
    {syncStatus}
    {problems}
    {activity}
    signingOut={app.signingOut}
    onSignOut={() => app.signOut()}
    onOpenSettings={() => (settingsOpen = true)}
  />
{:else if app.view === "connect"}
  <!-- Behind the open question, the form cannot be reached with Tab. -->
  <div inert={app.pendingAccount !== null}>
    <ConnectScreen controller={connect} {signIn} />
  </div>
  {#if app.pendingAccount}
    <AccountChangeDialog
      account={app.pendingAccount}
      busy={app.resolving}
      failed={app.resetFailed}
      onConfirm={() => app.confirmReset()}
      onCancel={() => app.cancelReset()}
    />
  {/if}
{:else}
  <div class="min-h-screen bg-canvas" aria-busy="true"></div>
{/if}
