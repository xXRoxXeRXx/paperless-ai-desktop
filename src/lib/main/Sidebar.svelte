<script lang="ts">
  import Plus from "lucide-svelte/icons/plus";
  import { _ } from "svelte-i18n";
  import type { AccountSession } from "../accounts/account-session.svelte";
  import AccountStatusIcon, { ACCOUNT_STATUS } from "../accounts/AccountStatusIcon.svelte";
  import type { AppController } from "../app/app-controller.svelte";
  import logo from "../assets/logo.png";
  import { instanceHost } from "../sync/sync-status-controller.svelte";
  import { APP_PAGES } from "./navigation";

  let { app, onAddAccount }: { app: AppController; onAddAccount: () => void } = $props();

  const entry =
    "flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-[0.86rem] transition-colors focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent";
  const open = "bg-surface-3 font-semibold text-fg";
  const closed = "font-medium text-muted hover:bg-surface-3/60 hover:text-fg";

  const isOpen = (session: AccountSession) => app.page === "account" && app.selected === session;
  const statusText = (session: AccountSession) => $_(ACCOUNT_STATUS[session.status].label);
</script>

<!-- The Accounts, each a tab, above the pages of the app. Only the list of Accounts scrolls. -->
<aside class="flex w-60 shrink-0 flex-col border-r border-border bg-sheet px-3 pt-5 pb-4 select-none">
  <div class="flex shrink-0 items-center gap-2.5 px-2">
    <img src={logo} alt="" class="size-8 shrink-0 object-contain" />
    <div class="min-w-0 leading-tight">
      <p class="truncate text-[0.9rem] font-semibold text-fg">{$_("app_brand")}</p>
      <p class="truncate text-[0.68rem] font-semibold tracking-wider text-faint uppercase">{$_("app_brand_subtitle")}</p>
    </div>
  </div>

  <nav class="mt-6 flex min-h-0 flex-1 flex-col" aria-labelledby="sidebar-accounts">
    <h2 id="sidebar-accounts" class="shrink-0 px-3 pb-1.5 text-[0.75rem] font-medium text-faint">{$_("accounts_title")}</h2>
    <ul class="relative min-h-0 space-y-0.5 overflow-y-auto overscroll-none" data-testid="account-list">
      {#each app.sessions as session (session.id)}
        <li>
          <button
            type="button"
            class="{entry} {isOpen(session) ? open : closed}"
            aria-current={isOpen(session) ? "page" : undefined}
            title={`${session.account.displayName}\n${session.account.instanceUrl}\n${statusText(session)}`}
            onclick={() => app.openAccount(session.id)}
            data-testid="account-tab"
          >
            <AccountStatusIcon status={session.status} />
            <span class="min-w-0 flex-1 leading-tight">
              <span class="block truncate" data-testid="account-tab-name">{session.account.displayName}</span>
              <span class="block truncate text-[0.72rem] font-normal text-faint">{instanceHost(session.account.instanceUrl)}</span>
              <span class="sr-only">{statusText(session)}</span>
            </span>
            {#if session.failedCount > 0}
              <span
                class="shrink-0 rounded-full border border-danger/15 bg-danger-soft px-1.5 text-[0.72rem] font-semibold text-danger tabular-nums"
                data-testid="account-tab-failed"
              >
                <span aria-hidden="true">{session.failedCount}</span>
                <span class="sr-only">{$_("accounts_failed", { values: { count: session.failedCount } })}</span>
              </span>
            {/if}
          </button>
        </li>
      {/each}
    </ul>
    <button type="button" class="{entry} {closed} mt-0.5 shrink-0" onclick={onAddAccount} data-testid="account-add">
      <Plus class="size-4 shrink-0 text-faint" aria-hidden="true" />
      <span class="truncate">{$_("accounts_add")}</span>
    </button>
  </nav>

  <nav class="mt-4 shrink-0 border-t border-border pt-3" aria-label={$_("nav_label")}>
    <ul class="space-y-0.5">
      {#each APP_PAGES as { page, label, icon: Icon } (page)}
        {@const active = app.page === page}
        <li>
          <button
            type="button"
            class="{entry} {active ? open : closed}"
            aria-current={active ? "page" : undefined}
            onclick={() => app.openPage(page)}
            data-testid="nav-{page}"
          >
            <Icon class="size-4 shrink-0 {active ? 'text-accent-text' : 'text-faint'}" aria-hidden="true" />
            <span class="truncate">{$_(label)}</span>
          </button>
        </li>
      {/each}
    </ul>
  </nav>
</aside>
