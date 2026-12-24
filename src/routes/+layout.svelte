<script lang="ts">
  import "../app.css";
  import "#lib/i18n/index.ts";
  import { dev } from "$app/env";
  import { suppressBrowserDefaults } from "#lib/ui/browser-defaults.ts";
  import { onMount, type Snippet } from "svelte";

  let { children }: { children: Snippet } = $props();

  // In development the menu stays for "Inspect", and reloading is useful.
  onMount(() => (dev ? undefined : suppressBrowserDefaults()));
</script>

{@render children()}
