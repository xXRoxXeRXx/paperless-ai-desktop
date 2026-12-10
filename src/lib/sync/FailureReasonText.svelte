<script lang="ts">
  import { _ } from "svelte-i18n";
  import type { FailureReason } from "../tauri/desktop-adapter";
  import { reasonView } from "./failure-reason";

  /** A Failed Synchronization's reason: the app's translated text, or the Instance's message as it is. */
  let { reason, fallback = null }: { reason: FailureReason | null; fallback?: string | null } = $props();

  const view = $derived(reasonView(reason));
</script>

{#if view?.key}
  {$_(view.key)}
  {#if view.detail}
    <span class="mt-0.5 block font-mono text-[0.75rem] text-muted" data-testid="failure-detail">{view.detail}</span>
  {/if}
{:else if view?.text}
  {view.text}
{:else if fallback}
  {fallback}
{/if}
