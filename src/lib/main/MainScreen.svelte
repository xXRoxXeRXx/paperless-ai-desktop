<script lang="ts">
  import { _ } from "svelte-i18n";
  import LogsView from "../activity/LogsView.svelte";
  import type { ActivityController } from "../activity/activity-controller.svelte";
  import type { LogsController } from "../activity/logs-controller.svelte";
  import logo from "../assets/logo.png";
  import type { WatchedFoldersController } from "../folders/watched-folders-controller.svelte";
  import type { InstanceController } from "../instance/instance-controller.svelte";
  import type { ProblemsController } from "../problems/problems-controller.svelte";
  import type { AboutController } from "../settings/about-controller.svelte";
  import InfoView from "../settings/InfoView.svelte";
  import SignOutFailed from "../app/SignOutFailed.svelte";
  import SettingsView from "../settings/SettingsView.svelte";
  import type { SettingsController } from "../settings/settings-controller.svelte";
  import SyncView from "../sync/SyncView.svelte";
  import { instanceHost, type SyncStatusController } from "../sync/sync-status-controller.svelte";
  import type { Account } from "../tauri/desktop-adapter";
  import type { UpdateController } from "../update/update-controller.svelte";
  import { labelOf, NAVIGATION_GROUPS, type MainView } from "./navigation";

  let {
    account,
    folders,
    instance,
    syncStatus,
    problems,
    activity,
    logs,
    settings,
    about,
    updates,
    initialView = "sync",
    signingOut = false,
    signOutFailed = false,
    onSignOut,
    onSignInAgain,
  }: {
    account: Account;
    folders: WatchedFoldersController;
    instance: InstanceController;
    syncStatus: SyncStatusController;
    problems: ProblemsController;
    activity: ActivityController;
    logs: LogsController;
    settings: SettingsController;
    about: AboutController;
    updates: UpdateController;
    initialView?: MainView;
    signingOut?: boolean;
    signOutFailed?: boolean;
    onSignOut?: () => void;
    onSignInAgain?: () => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let view = $state<MainView>(initialView);
  let content = $state<HTMLElement>();

  function show(next: MainView) {
    if (view === next) return;
    view = next;
    if (content) content.scrollTop = 0;
  }
</script>

<!-- The main window: the sidebar on the left, the open view on the right. -->
<div class="flex h-screen overflow-hidden bg-canvas" data-testid="app-root">
  <aside class="flex w-56 shrink-0 flex-col justify-between border-r border-border bg-sheet px-3 pt-5 pb-4 select-none">
    <div class="min-h-0 space-y-6 overflow-y-auto">
      <div class="flex items-center gap-2.5 px-2">
        <img src={logo} alt="" class="size-8 shrink-0 object-contain" />
        <div class="min-w-0 leading-tight">
          <p class="truncate text-[0.9rem] font-semibold text-fg">{$_("app_brand")}</p>
          <p class="truncate text-[0.68rem] font-semibold tracking-wider text-faint uppercase">{$_("app_brand_subtitle")}</p>
        </div>
      </div>

      <nav class="space-y-4" aria-label={$_("nav_label")}>
        {#each NAVIGATION_GROUPS as group, index (index)}
          <ul class="space-y-0.5">
            {#each group as entry (entry.view)}
              {@const active = view === entry.view}
              <li>
                <button
                  type="button"
                  class="flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-[0.86rem] transition-colors focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent {active
                    ? 'bg-surface-3 font-semibold text-fg'
                    : 'font-medium text-muted hover:bg-surface-3/60 hover:text-fg'}"
                  aria-current={active ? "page" : undefined}
                  onclick={() => show(entry.view)}
                  data-testid="nav-{entry.view}"
                >
                  <entry.icon class="size-4 shrink-0 {active ? 'text-accent-text' : 'text-faint'}" aria-hidden="true" />
                  <span class="truncate">{$_(entry.label)}</span>
                </button>
              </li>
            {/each}
          </ul>
        {/each}
      </nav>
    </div>

    <div class="flex items-center gap-2.5 border-t border-border px-2 pt-3" title={account.instanceUrl}>
      <span
        class="grid size-7 shrink-0 place-items-center rounded-full bg-accent-soft text-[0.78rem] font-semibold text-accent-text"
        aria-hidden="true"
      >
        {account.displayName.trim().charAt(0).toUpperCase()}
      </span>
      <div class="min-w-0 leading-tight">
        <p class="sr-only">{$_("main_signed_in_as")}</p>
        <p class="truncate text-[0.8rem] font-medium text-fg" data-testid="account-name">{account.displayName}</p>
        <p class="truncate text-[0.72rem] text-faint">{instanceHost(account.instanceUrl)}</p>
      </div>
    </div>
  </aside>

  <div class="flex min-w-0 flex-1 flex-col">
    <header class="flex h-14 shrink-0 items-center px-8">
      <h1 class="text-[19px] font-semibold tracking-tight text-fg">{$_(labelOf(view))}</h1>
    </header>
    <main bind:this={content} class="min-h-0 flex-1 overflow-y-auto px-8 pt-2 pb-10">
      <div class="mx-auto w-full max-w-[760px]">
        {#if signOutFailed}<SignOutFailed class="mb-5" />{/if}
        {#if view === "sync"}
          <SyncView {account} {folders} {instance} {syncStatus} {problems} {onSignInAgain} />
        {:else if view === "logs"}
          <LogsView {activity} {logs} instanceKind={account.kind} />
        {:else if view === "settings"}
          <SettingsView controller={settings} {instance} {updates} {account} {signingOut} {onSignOut} />
        {:else}
          <InfoView {about} {instance} />
        {/if}
      </div>
    </main>
  </div>
</div>
