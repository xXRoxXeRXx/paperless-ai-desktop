<script lang="ts">
  // One module per icon: the package barrel would make Vite and Vitest load every icon.
  import Check from "lucide-svelte/icons/check";
  import Copy from "lucide-svelte/icons/copy";
  import { _ } from "svelte-i18n";

  /**
   * Which address an administrator has to allow for the single sign-on of apps. Paperless-AI refuses
   * an unknown app in the browser only, so this app cannot tell when it is needed.
   */
  let { address }: { address: string } = $props();

  let copied = $state(false);

  async function copy() {
    try {
      await navigator.clipboard.writeText(address);
      copied = true;
    } catch {
      // The address can still be selected.
    }
  }
</script>

<div class="rounded-xl border border-border bg-surface p-4 text-[13px]" data-testid="return-address">
  <p class="font-medium text-fg">{$_("signin_sso_not_allowed_title")}</p>
  <p class="mt-1 leading-relaxed text-muted">{$_("signin_sso_not_allowed_hint")}</p>
  <code class="mt-2 block break-all text-fg select-text">{address}</code>
  <button class="link-button mt-2 flex items-center gap-1" type="button" onclick={() => void copy()}>
    {#if copied}
      <Check class="size-3.5" aria-hidden="true" />
    {:else}
      <Copy class="size-3.5" aria-hidden="true" />
    {/if}
    <span aria-live="polite">{$_(copied ? "signin_sso_copied" : "signin_sso_copy")}</span>
  </button>
</div>
