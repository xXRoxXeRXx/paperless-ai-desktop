<script lang="ts">
  import "../app.css";
  import "#lib/i18n/index.ts";
  import type { Snippet } from "svelte";

  let { children }: { children: Snippet } = $props();
</script>

{@render children()}
