<script lang="ts">
  import { _ } from "svelte-i18n";
  import AccountDetails from "../accounts/AccountDetails.svelte";
  import type { AccountSession } from "../accounts/account-session.svelte";
  import AccountUnavailable from "../accounts/AccountUnavailable.svelte";
  import SignOutFailed from "../accounts/SignOutFailed.svelte";
  import ActivitySection from "../activity/ActivitySection.svelte";
  import SyncView from "../sync/SyncView.svelte";
  import { ACCOUNT_PAGES, type AccountPage } from "./navigation";

  let {
    session,
    onAddAccount,
    onSignInAgain,
  }: { session: AccountSession; onAddAccount?: () => void; onSignInAgain?: () => void } = $props();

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
    <h1 class="truncate text-[19px] font-semibold tracking-tight text-fg" title={session.account.name} data-testid="account-name">
      {session.account.name}
    </h1>
    {#if session.state === "unavailable"}
      <p class="truncate pt-0.5 pb-3 font-mono text-[0.8rem] text-muted">{session.account.instanceUrl}</p>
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
  <main bind:this={content} class="min-h-0 flex-1 overflow-y-auto px-8 pt-6 pb-10">
    <div class="mx-auto w-full max-w-[760px]">
      {#if session.signOutFailed}<SignOutFailed class="mb-5" />{/if}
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
