<script lang="ts">
  import { onMount } from "svelte";
  import { LogsController } from "#lib/activity/logs-controller.svelte.ts";
  import AccountUnavailableScreen from "#lib/app/AccountUnavailableScreen.svelte";
  import { AppController } from "#lib/app/app-controller.svelte.ts";
  import ConnectScreen from "#lib/connect/ConnectScreen.svelte";
  import { ConnectController } from "#lib/connect/connect-controller.svelte.ts";
  import { SignInController } from "#lib/connect/sign-in-controller.svelte.ts";
  import AccountScreen from "#lib/main/AccountScreen.svelte";
  import { AboutController } from "#lib/settings/about-controller.svelte.ts";
  import { SettingsController } from "#lib/settings/settings-controller.svelte.ts";
  import { desktopAdapter } from "#lib/tauri/desktop-adapter.ts";
  import UpdateDialog from "#lib/update/UpdateDialog.svelte";
  import { UpdateController } from "#lib/update/update-controller.svelte.ts";

  const app = new AppController(desktopAdapter);
  const signIn = new SignInController(desktopAdapter, (status) => app.apply(status));
  const connect = new ConnectController(desktopAdapter, (instance) => signIn.setInstance(instance));
  const logs = new LogsController(desktopAdapter);
  const settings = new SettingsController(desktopAdapter);
  const about = new AboutController(desktopAdapter);
  const updates = new UpdateController(desktopAdapter);

  function cancelSignIn() {
    // Nothing the user typed stays in the form.
    signIn.backToPassword();
    void app.cancelSignIn();
  }

  onMount(() => {
    let stopped = false;
    let stopUpdates = () => {};
    // Language, theme and accent apply before the first screen shows, also on the connect screen.
    // Updates are checked once the stored setting is known: at start, then every 24 hours.
    void settings.load().then(() => {
      if (!stopped) stopUpdates = updates.start(() => settings.preferences.checkForUpdates);
    });
    const stopThemeWatch = settings.watchSystemTheme();
    const stopAccountWatch = app.watchChanges();
    void app.load();
    void signIn.load();
    return () => {
      stopped = true;
      stopThemeWatch();
      stopAccountWatch();
      stopUpdates();
    };
  });
</script>

{#if app.view === "main" && app.account}
  <!-- Another Account gets a new screen, so it never shows what was read for this one. -->
  {#key app.account.id}
    <AccountScreen
      adapter={desktopAdapter}
      account={app.account}
      {logs}
      {settings}
      {about}
      {updates}
      signingOut={app.signingOut}
      signOutFailed={app.signOutFailed}
      onSignOut={() => app.signOut()}
      onSignInAgain={() => app.signInAgain()}
    />
  {/key}
{:else if app.view === "connect"}
  <ConnectScreen controller={connect} {signIn} onCancel={app.canCancelSignIn ? cancelSignIn : undefined} />
{:else if app.view === "unavailable" && app.unavailableAccount}
  <AccountUnavailableScreen
    account={app.unavailableAccount}
    signingOut={app.signingOut}
    signOutFailed={app.signOutFailed}
    onSignOut={() => app.signOut()}
  />
{:else}
  <div class="min-h-screen bg-canvas" aria-busy="true"></div>
{/if}

{#if updates.dialogOpen}
  <UpdateDialog controller={updates} />
{/if}
