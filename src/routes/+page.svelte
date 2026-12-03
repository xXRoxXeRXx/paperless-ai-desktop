<script lang="ts">
  import { onMount } from "svelte";
  import { AppController } from "#lib/app/app-controller.svelte.ts";
  import ConnectScreen from "#lib/connect/ConnectScreen.svelte";
  import { ConnectController } from "#lib/connect/connect-controller.svelte.ts";
  import { SignInController } from "#lib/connect/sign-in-controller.svelte.ts";
  import MainScreen from "#lib/main/MainScreen.svelte";
  import { desktopAdapter } from "#lib/tauri/desktop-adapter.ts";

  const app = new AppController(desktopAdapter);
  const connect = new ConnectController(desktopAdapter);
  const signIn = new SignInController(desktopAdapter, (account) => app.signedIn(account));

  onMount(() => {
    void app.load();
    void signIn.load();
  });
</script>

{#if app.view === "main" && app.account}
  <MainScreen account={app.account} />
{:else if app.view === "connect"}
  <ConnectScreen controller={connect} {signIn} />
{:else}
  <div class="min-h-screen bg-canvas" aria-busy="true"></div>
{/if}
