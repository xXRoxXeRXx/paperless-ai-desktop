<script lang="ts">
  import { onMount, untrack } from "svelte";
  import AccountSetupScreen from "#lib/accounts/AccountSetupScreen.svelte";
  import type { AccountSession } from "#lib/accounts/account-session.svelte.ts";
  import { AppController } from "#lib/app/app-controller.svelte.ts";
  import ConnectScreen from "#lib/connect/ConnectScreen.svelte";
  import { ConnectController } from "#lib/connect/connect-controller.svelte.ts";
  import { SignInController } from "#lib/connect/sign-in-controller.svelte.ts";
  import MainScreen from "#lib/main/MainScreen.svelte";
  import SendDialog from "#lib/send/SendDialog.svelte";
  import { SendController } from "#lib/send/send-controller.svelte.ts";
  import { AboutController } from "#lib/settings/about-controller.svelte.ts";
  import { LogsController } from "#lib/settings/logs-controller.svelte.ts";
  import { SettingsController } from "#lib/settings/settings-controller.svelte.ts";
  import { desktopAdapter } from "#lib/tauri/desktop-adapter.ts";
  import UpdateDialog from "#lib/update/UpdateDialog.svelte";
  import { UpdateController } from "#lib/update/update-controller.svelte.ts";

  const app = new AppController(desktopAdapter);
  const signIn = new SignInController(desktopAdapter, (outcome) => {
    // The form comes back by itself once the last Account is removed.
    clearSignIn();
    app.signedIn(outcome);
  });
  const connect = new ConnectController(desktopAdapter, (instance, options) => signIn.setInstance(instance, options));
  const logs = new LogsController(desktopAdapter);
  const settings = new SettingsController(desktopAdapter);
  const about = new AboutController(desktopAdapter);
  const updates = new UpdateController(desktopAdapter);
  const send = new SendController(desktopAdapter, app);

  /** Opens the connect screen with an empty form, or for the Account to sign in to again. */
  function openSignIn(session?: AccountSession) {
    connect.open(session?.account);
    signIn.reset(session?.id);
    app.openSignIn(session?.id);
  }

  /** Nothing the user typed stays in the form. */
  function clearSignIn() {
    connect.open();
    signIn.reset();
  }

  function cancelSignIn() {
    clearSignIn();
    app.cancelSignIn();
  }

  // Files the app was started with wait until the Accounts are known.
  $effect(() => {
    if (app.loaded) untrack(() => void send.check());
  });

  onMount(() => {
    let stopped = false;
    let stopUpdates = () => {};
    // Language, theme and accent apply before the first screen shows, also on the connect screen.
    // Updates are checked once the stored setting is known: at start, then every 24 hours.
    void Promise.all([settings.load(), updates.load()]).then(() => {
      if (!stopped) stopUpdates = updates.start(() => settings.preferences.checkForUpdates);
    });
    const stopThemeWatch = settings.watchSystemTheme();
    const stopAccountWatch = app.watchChanges();
    const stopDeclinedWatch = signIn.watchDeclined();
    const stopSendWatch = send.watch();
    void app.load();
    void signIn.load();
    return () => {
      stopped = true;
      stopThemeWatch();
      stopAccountWatch();
      stopDeclinedWatch();
      stopSendWatch();
      stopUpdates();
    };
  });
</script>

{#if app.view === "main"}
  <MainScreen
    {app}
    {logs}
    {settings}
    {about}
    {updates}
    onAddAccount={() => openSignIn()}
    onSignInAgain={openSignIn}
  />
{:else if app.view === "connect"}
  <ConnectScreen controller={connect} {signIn} onCancel={app.canCancelSignIn ? cancelSignIn : undefined} />
{:else if app.setup}
  <AccountSetupScreen setup={app.setup} />
{:else}
  <div class="min-h-screen bg-canvas" aria-busy="true"></div>
{/if}

{#if send.view}
  <SendDialog controller={send} />
{/if}

{#if updates.dialogOpen}
  <UpdateDialog controller={updates} />
{/if}
