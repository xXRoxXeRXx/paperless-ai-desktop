<script lang="ts">
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import { _ } from "svelte-i18n";
  import { instanceNameKey } from "../instance/instance-name";
  import type { Account } from "../tauri/desktop-adapter";
  import Modal from "../ui/Modal.svelte";

  let {
    account,
    busy,
    onConfirm,
    onCancel,
  }: {
    account: Account;
    busy: boolean;
    onConfirm: () => void;
    onCancel: () => void;
  } = $props();

  const instance = $derived($_(instanceNameKey(account.kind)));
</script>

<Modal role="alertdialog" size="md" {busy} {onCancel} describedBy="remove-account-text" testid="remove-account-dialog">
  {#snippet title()}
    <span class="break-words">{$_("remove_account_title", { values: { name: account.name } })}</span>
  {/snippet}
  <div id="remove-account-text" class="mt-2 space-y-2 text-sm leading-relaxed text-muted">
    <!-- Two Accounts may have the same name. -->
    <p class="font-mono text-[0.8rem] break-all text-fg">{account.instanceUrl}</p>
    <p>{$_("remove_account_text")}</p>
    <p>{$_("remove_account_keeps", { values: { instance } })}</p>
    {#if account.kind === "paperlessNgx"}<p>{$_("sign_out_ngx_text")}</p>{/if}
  </div>
  {#snippet footer()}
    <!-- Keeping the Account is the safe answer, so it has the focus. -->
    <button class="btn btn-ghost" type="button" disabled={busy} data-autofocus onclick={onCancel}>
      {$_("remove_account_cancel")}
    </button>
    <button class="btn btn-danger" type="button" disabled={busy} onclick={onConfirm} data-testid="account-remove-confirm">
      {#if busy}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
      {$_("remove_account")}
    </button>
  {/snippet}
</Modal>
