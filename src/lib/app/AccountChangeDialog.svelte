<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import { _ } from "svelte-i18n";
  import type { Account } from "../tauri/desktop-adapter";
  import Modal from "../ui/Modal.svelte";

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
</script>

<Modal role="alertdialog" {busy} {onCancel} describedBy="account-change-text" testid="account-change-dialog">
  {#snippet title()}{$_("account_change_title")}{/snippet}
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
  {#snippet footer()}
    <!-- The safe answer has the focus: Enter does not wipe the history by accident. -->
    <button class="btn btn-ghost" type="button" disabled={busy} data-autofocus onclick={onCancel}>
      {$_("account_change_cancel")}
    </button>
    <button class="btn btn-danger" type="button" disabled={busy} onclick={onConfirm}>
      {#if busy}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
      {$_("account_change_confirm")}
    </button>
  {/snippet}
</Modal>
