<script lang="ts">
  import CircleCheck from "lucide-svelte/icons/circle-check";
  import { _ } from "svelte-i18n";
  import AccountActionFailed from "../accounts/AccountActionFailed.svelte";
  import AccountDetails from "../accounts/AccountDetails.svelte";
  import type { AccountSession } from "../accounts/account-session.svelte";
  import AccountUnavailable from "../accounts/AccountUnavailable.svelte";
  import ActivitySection from "../activity/ActivitySection.svelte";
  import SyncView from "../sync/SyncView.svelte";
  import { ACCOUNT_PAGES, type AccountPage } from "./navigation";

  let {
    session,
    alreadyAdded = false,
    onDismiss,
    onAddAccount,
    onSignInAgain,
  }: {
    session: AccountSession;
    /** The user wanted to add this Account, but it was there already. */
    alreadyAdded?: boolean;
    onDismiss?: () => void;
    onAddAccount?: () => void;
    onSignInAgain?: () => void;
  } = $props();

  let page = $state<AccountPage>("sync");
  let content = $state<HTMLElement>();

  function show(next: AccountPage) {
    if (page === next) return;
    page = next;
    if (content) content.scrollTop = 0;
  }
</script>

<!-- One Account: its name and its pages. -->
<div class="flex min-w-0 flex-1 flex-col" data-testid="account-screen">
  <header class="shrink-0 border-b border-border px-8 pt-4">
    <h1 class="truncate text-[19px] font-semibold tracking-tight text-fg" title={session.account.displayName} data-testid="account-name">
      {session.account.displayName}
    </h1>
    {#if session.state === "unavailable"}
      <p class="truncate pt-0.5 pb-3 text-[0.8rem] text-muted">{session.account.instanceUrl}</p>
    {:else}
      <nav class="mt-2 -mb-px flex gap-5" aria-label={$_("account_nav_label")}>
        {#each ACCOUNT_PAGES as { page: target, label } (target)}
          {@const active = page === target}
          <button
            type="button"
            class="border-b-2 pt-1 pb-2 text-[0.86rem] transition-colors focus-visible:outline-2 focus-visible:outline-accent {active
              ? 'border-accent font-semibold text-fg'
              : 'border-transparent font-medium text-muted hover:text-fg'}"
            aria-current={active ? "page" : undefined}
            onclick={() => show(target)}
            data-testid="account-page-{target}"
          >
            {$_(label)}
          </button>
        {/each}
      </nav>
    {/if}
  </header>
  <main bind:this={content} class="relative min-h-0 flex-1 overflow-y-auto overscroll-none px-8 pt-6 pb-10">
    <div class="mx-auto w-full max-w-[760px]">
      {#if alreadyAdded}
        <div class="alert alert-success mb-5" role="status" data-testid="account-already-added">
          <CircleCheck class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          <div class="min-w-0 flex-1 text-fg">{$_("account_already_added")}</div>
          <button class="btn btn-ghost -my-1.5" type="button" onclick={onDismiss}>{$_("account_already_added_dismiss")}</button>
        </div>
      {/if}
      {#if session.signOutFailed}
        <AccountActionFailed class="mb-5" message="sign_out_failed" testid="sign-out-failed" />
      {/if}
      {#if session.removeFailed}
        <AccountActionFailed class="mb-5" message="remove_account_failed" testid="account-remove-failed" />
      {/if}
      {#if session.state === "unavailable"}
        <AccountUnavailable {session} {onSignInAgain} />
      {:else if page === "sync"}
        <SyncView {session} {onSignInAgain} {onAddAccount} />
      {:else if page === "activity"}
        <ActivitySection controller={session.activity} instanceKind={session.account.kind} />
      {:else}
        <AccountDetails {session} {onSignInAgain} />
      {/if}
    </div>
  </main>
</div>
