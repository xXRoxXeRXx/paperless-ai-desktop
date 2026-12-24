<script lang="ts">
  import Trash2 from "lucide-svelte/icons/trash-2";
  import { _ } from "svelte-i18n";
  import type { AccountSession } from "./account-session.svelte";
  import RemoveAccountDialog from "./RemoveAccountDialog.svelte";

  let { session }: { session: AccountSession } = $props();
</script>

<!-- Makes the app forget the Account, after a question. -->
<button
  class="btn btn-secondary"
  type="button"
  disabled={session.signingOut}
  onclick={() => session.askRemove()}
  data-testid="account-remove"
>
  <Trash2 class="size-4" aria-hidden="true" />
  {$_("remove_account")}
</button>

{#if session.confirmingRemoval}
  <RemoveAccountDialog
    account={session.account}
    busy={session.removing}
    onConfirm={() => void session.confirmRemove()}
    onCancel={() => session.cancelRemove()}
  />
{/if}
