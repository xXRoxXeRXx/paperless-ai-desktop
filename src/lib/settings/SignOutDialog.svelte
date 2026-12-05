<script lang="ts">
  import LogOut from "lucide-svelte/icons/log-out";
  import { _ } from "svelte-i18n";

  let { onConfirm, onCancel }: { onConfirm: () => void; onCancel: () => void } = $props();

  let cancelButton = $state<HTMLButtonElement | null>(null);

  // The safe answer has the focus.
  $effect(() => {
    cancelButton?.focus();
  });

  function keydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      onCancel();
    }
  }
</script>

<svelte:window onkeydown={keydown} />

<!-- Signing out of a Paperless-ngx Instance: its API Token stays valid, because Paperless-ngx has no API to revoke it. -->
<div class="fixed inset-0 z-50 flex items-center justify-center p-6">
  <div class="animate-backdrop absolute inset-0 bg-[rgb(10_10_20/0.35)] backdrop-blur-[3px] dark:bg-black/60" aria-hidden="true"></div>
  <div
    class="animate-pop relative w-full max-w-sm rounded-3xl border border-border bg-surface shadow-pop"
    role="alertdialog"
    aria-modal="true"
    aria-labelledby="sign-out-title"
    aria-describedby="sign-out-text"
    data-testid="sign-out-dialog"
  >
    <div class="px-6 pt-5 pb-4">
      <h2 id="sign-out-title" class="text-base font-semibold tracking-tight text-fg">{$_("sign_out_ngx_title")}</h2>
      <p id="sign-out-text" class="mt-2 text-sm leading-relaxed text-muted">{$_("sign_out_ngx_text")}</p>
    </div>
    <div class="flex justify-end gap-2 rounded-b-3xl border-t border-border bg-surface-2/70 px-6 py-3.5">
      <button class="btn btn-ghost" type="button" bind:this={cancelButton} onclick={onCancel}>
        {$_("sign_out_ngx_cancel")}
      </button>
      <button class="btn btn-primary" type="button" onclick={onConfirm}>
        <LogOut class="size-4" aria-hidden="true" />
        {$_("main_sign_out")}
      </button>
    </div>
  </div>
</div>
