<script lang="ts">
  import { _ } from "svelte-i18n";
</script>

<main class="flex h-screen w-screen flex-col items-center justify-center gap-2 bg-canvas p-8 text-center" data-testid="app-root">
  <h1 class="text-xl font-semibold text-fg">{$_("app_name")}</h1>
  <p class="max-w-md text-muted">{$_("home_tagline")}</p>
</main>
