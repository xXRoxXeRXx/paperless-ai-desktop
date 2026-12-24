<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import LogIn from "lucide-svelte/icons/log-in";
  import { _ } from "svelte-i18n";
  import type { AccountSession } from "./account-session.svelte";
  import RemoveAccountButton from "./RemoveAccountButton.svelte";
  import SignOutButton from "./SignOutButton.svelte";

  let { session, onSignInAgain }: { session: AccountSession; onSignInAgain?: () => void } = $props();
</script>

<!-- The Account's database cannot be opened: nothing of it can be shown. -->
<div data-testid="account-unavailable">
  <div class="alert alert-danger" role="alert">
    <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
    <div class="min-w-0 flex-1">
      <p class="font-medium text-fg">{$_("account_unavailable_title")}</p>
      <p class="mt-1">{$_("account_unavailable_text")}</p>
    </div>
  </div>
  {#if !session.signedIn}
    <p class="mt-5 text-[0.86rem] text-fg" role="status">{$_("account_unavailable_signed_out")}</p>
  {/if}
  <div class="{session.signedIn ? 'mt-5' : 'mt-3'} flex flex-wrap gap-3">
    {#if session.signedIn}
      <SignOutButton {session} />
    {:else}
      <button class="btn btn-secondary" type="button" onclick={onSignInAgain}>
        <LogIn class="size-4" aria-hidden="true" />
        {$_("status_sign_in_again")}
      </button>
    {/if}
    <RemoveAccountButton {session} />
  </div>
</div>
