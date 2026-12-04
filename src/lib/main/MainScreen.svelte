<script lang="ts">
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import LockOpen from "lucide-svelte/icons/lock-open";
  import LogOut from "lucide-svelte/icons/log-out";
  import Settings from "lucide-svelte/icons/settings";
  import { _ } from "svelte-i18n";
  import ActivitySection from "../activity/ActivitySection.svelte";
  import type { ActivityController } from "../activity/activity-controller.svelte";
  import WatchedFoldersSection from "../folders/WatchedFoldersSection.svelte";
  import type { WatchedFoldersController } from "../folders/watched-folders-controller.svelte";
  import ProblemsSection from "../problems/ProblemsSection.svelte";
  import type { ProblemsController } from "../problems/problems-controller.svelte";
  import SyncStatusPanel from "../sync/SyncStatusPanel.svelte";
  import type { SyncStatusController } from "../sync/sync-status-controller.svelte";
  import type { Account } from "../tauri/desktop-adapter";

  let {
    account,
    folders,
    syncStatus,
    problems,
    activity,
    signingOut = false,
    onSignOut,
    onOpenSettings,
  }: {
    account: Account;
    folders: WatchedFoldersController;
    syncStatus: SyncStatusController;
    problems: ProblemsController;
    activity: ActivityController;
    signingOut?: boolean;
    onSignOut?: () => void;
    onOpenSettings?: () => void;
  } = $props();

  const encrypted = $derived(!account.instanceUrl.toLowerCase().startsWith("http://"));
</script>

<!-- The main window: the signed-in Account, its Instance and the overall state, the Failed
     Synchronizations when there are any, the Watched Folders, then the Activity log. -->
<main class="min-h-screen bg-canvas px-6 py-8" data-testid="app-root">
  <div class="mx-auto w-full max-w-[720px]">
    <div class="flex items-center justify-between gap-3">
      <p class="text-[13px] font-medium text-muted">{$_("app_name")}</p>
      <button class="btn btn-ghost -mr-3" type="button" onclick={() => onOpenSettings?.()}>
        <Settings class="size-4" aria-hidden="true" />
        {$_("settings_open")}
      </button>
    </div>
    <header class="mt-3 rounded-xl border border-border bg-sheet shadow-card" data-testid="account-header">
      <div class="flex items-center gap-3 p-4">
        <div
          class="grid size-10 shrink-0 place-items-center rounded-full bg-accent-soft text-[15px] font-semibold text-accent-text"
          aria-hidden="true"
        >
          {account.displayName.trim().charAt(0).toUpperCase()}
        </div>
        <div class="min-w-0 flex-1">
          <p class="text-[0.8rem] text-muted">{$_("main_signed_in_as")}</p>
          <p class="truncate text-[15px] font-semibold text-fg" data-testid="account-name">{account.displayName}</p>
          <p class="truncate font-mono text-[0.8rem] text-muted" data-testid="account-instance">{account.instanceUrl}</p>
          <div class="mt-1.5 flex flex-wrap gap-1.5">
            {#if syncStatus.archiveMode}
              <span
                class="rounded-full border border-border bg-surface-2 px-2 py-0.5 text-[0.72rem] font-medium text-muted"
                data-testid="account-mode"
              >
                {syncStatus.archiveMode === "builtin" ? $_("main_mode_builtin") : $_("main_mode_companion")}
              </span>
            {/if}
            {#if !encrypted}
              <span
                class="inline-flex items-center gap-1 rounded-full border border-warn/15 bg-warn-soft px-2 py-0.5 text-[0.72rem] font-medium text-warn"
                title={$_("connect_not_encrypted_hint")}
                data-testid="account-not-encrypted"
              >
                <LockOpen class="size-3" aria-hidden="true" />
                {$_("connect_not_encrypted")}
              </span>
            {/if}
          </div>
        </div>
        <button class="btn btn-secondary" type="button" disabled={signingOut} onclick={() => onSignOut?.()}>
          {#if signingOut}
            <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
          {:else}
            <LogOut class="size-4" aria-hidden="true" />
          {/if}
          {$_("main_sign_out")}
        </button>
      </div>
      <div class="border-t border-border px-4 py-3.5">
        <SyncStatusPanel controller={syncStatus} instanceUrl={account.instanceUrl} onSignInAgain={() => onSignOut?.()} />
      </div>
    </header>
    <ProblemsSection controller={problems} />
    <WatchedFoldersSection controller={folders} />
    <ActivitySection controller={activity} />
  </div>
</main>
