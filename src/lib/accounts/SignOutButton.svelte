<script lang="ts">
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import LogOut from "lucide-svelte/icons/log-out";
  import { _ } from "svelte-i18n";
  import type { AccountSession } from "./account-session.svelte";
  import SignOutDialog from "./SignOutDialog.svelte";

  let { session }: { session: AccountSession } = $props();
</script>

<!-- Signs the Account out, after a question where that leaves its credentials valid. -->
<button
  class="btn btn-secondary"
  type="button"
  disabled={session.signingOut}
  onclick={() => void session.requestSignOut()}
  data-testid="account-sign-out"
>
  {#if session.signingOut}
    <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
  {:else}
    <LogOut class="size-4" aria-hidden="true" />
  {/if}
  {$_("main_sign_out")}
</button>

{#if session.confirmingSignOut}
  <SignOutDialog onConfirm={() => void session.confirmSignOut()} onCancel={() => session.cancelSignOut()} />
{/if}
