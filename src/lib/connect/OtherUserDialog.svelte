<script lang="ts">
  import { _ } from "svelte-i18n";
  import type { Account } from "../tauri/desktop-adapter";
  import Modal from "../ui/Modal.svelte";
  import type { OtherUser } from "./sign-in-controller.svelte";

  let {
    account,
    otherUser,
    busy,
    onAccept,
    onDecline,
  }: {
    /** The Account the user wanted to sign in to again. */
    account: Account;
    otherUser: OtherUser;
    busy: boolean;
    onAccept: () => void;
    onDecline: () => void;
  } = $props();

  const existing = $derived(otherUser.existing);
</script>

<!-- Somebody else signed in to an Account: that Account stays as it is, whatever the answer. -->
<Modal role="alertdialog" size="md" {busy} onCancel={onDecline} describedBy="other-user-text" testid="other-user-dialog">
  {#snippet title()}
    <span class="break-words">{$_("other_user_title", { values: { user: otherUser.displayName } })}</span>
  {/snippet}
  <div id="other-user-text" class="mt-2 space-y-2 text-sm leading-relaxed break-words text-muted">
    <p>{$_("other_user_text", { values: { name: account.name, user: account.displayName } })}</p>
    <p>
      {existing
        ? $_("other_user_existing", { values: { user: otherUser.displayName, name: existing.name } })
        : $_("other_user_new", { values: { user: otherUser.displayName } })}
    </p>
  </div>
  {#snippet footer()}
    <!-- The safe answer has the focus. -->
    <button class="btn btn-ghost" type="button" data-autofocus disabled={busy} onclick={onDecline}>
      {$_("other_user_cancel")}
    </button>
    <button class="btn btn-primary" type="button" disabled={busy} onclick={onAccept}>
      {$_(existing ? "other_user_use" : "other_user_add")}
    </button>
  {/snippet}
</Modal>
