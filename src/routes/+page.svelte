<script lang="ts">
  import ConnectScreen from "#lib/connect/ConnectScreen.svelte";
  import { ConnectController } from "#lib/connect/connect-controller.svelte.ts";
  import { desktopAdapter } from "#lib/tauri/desktop-adapter.ts";

  const controller = new ConnectController(desktopAdapter);
</script>

<ConnectScreen {controller} />
