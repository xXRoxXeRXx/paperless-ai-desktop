<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import { _ } from "svelte-i18n";
  import type { Account } from "../tauri/desktop-adapter";

  let {
    account,
    busy,
    failed,
    onConfirm,
    onCancel,
  }: {
    account: Account;
    busy: boolean;
    failed: boolean;
    onConfirm: () => void;
    onCancel: () => void;
  } = $props();

  let cancelButton = $state<HTMLButtonElement | null>(null);

  // The safe answer has the focus: Enter does not wipe the history by accident.
  $effect(() => {
    cancelButton?.focus();
  });

  function keydown(event: KeyboardEvent) {
    if (event.key === "Escape" && !busy) {
      event.preventDefault();
      onCancel();
    }
  }
</script>

<svelte:window onkeydown={keydown} />

<div class="fixed inset-0 z-50 flex items-center justify-center p-6">
  <div class="animate-backdrop absolute inset-0 bg-[rgb(10_10_20/0.35)] backdrop-blur-[3px] dark:bg-black/60" aria-hidden="true"></div>
  <div
    class="animate-pop relative w-full max-w-sm rounded-3xl border border-border bg-surface shadow-pop"
    role="alertdialog"
    aria-modal="true"
    aria-labelledby="account-change-title"
    aria-describedby="account-change-text"
    data-testid="account-change-dialog"
  >
    <div class="px-6 pt-5 pb-4">
      <h2 id="account-change-title" class="text-base font-semibold tracking-tight text-fg">{$_("account_change_title")}</h2>
      <p id="account-change-text" class="mt-2 text-sm leading-relaxed text-muted">{$_("account_change_text")}</p>
      <p class="mt-3 truncate text-[0.83rem] text-muted">
        <span class="font-medium text-fg">{account.displayName}</span> · <span class="font-mono">{account.instanceUrl}</span>
      </p>
      {#if failed}
        <div class="alert alert-danger mt-4" role="alert">
          <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          <div class="min-w-0 flex-1 font-medium text-fg">{$_("account_change_failed")}</div>
        </div>
      {/if}
    </div>
    <div class="flex justify-end gap-2 rounded-b-3xl border-t border-border bg-surface-2/70 px-6 py-3.5">
      <button class="btn btn-ghost" type="button" disabled={busy} bind:this={cancelButton} onclick={onCancel}>
        {$_("account_change_cancel")}
      </button>
      <button class="btn btn-danger" type="button" disabled={busy} onclick={onConfirm}>
        {#if busy}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
        {$_("account_change_confirm")}
      </button>
    </div>
  </div>
</div>
