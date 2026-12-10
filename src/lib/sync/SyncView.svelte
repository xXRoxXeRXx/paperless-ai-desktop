<script lang="ts">
  import LockOpen from "lucide-svelte/icons/lock-open";
  import { onMount } from "svelte";
  import { _ } from "svelte-i18n";
  import WatchedFoldersSection from "../folders/WatchedFoldersSection.svelte";
  import type { WatchedFoldersController } from "../folders/watched-folders-controller.svelte";
  import ProblemsSection from "../problems/ProblemsSection.svelte";
  import type { InstanceController } from "../instance/instance-controller.svelte";
  import type { ProblemsController } from "../problems/problems-controller.svelte";
  import type { Account } from "../tauri/desktop-adapter";
  import SyncStatusPanel from "./SyncStatusPanel.svelte";
  import type { SyncStatusController } from "./sync-status-controller.svelte";

  let {
    account,
    folders,
    instance,
    syncStatus,
    problems,
    onSignInAgain,
  }: {
    account: Account;
    folders: WatchedFoldersController;
    instance: InstanceController;
    syncStatus: SyncStatusController;
    problems: ProblemsController;
    onSignInAgain?: () => void;
  } = $props();

  // The kind, archive mode and version are read each time the page opens.
  onMount(() => void instance.load());

  const encrypted = $derived(!account.instanceUrl.toLowerCase().startsWith("http://"));
</script>

<!-- Synchronization: the overall state of the Instance, the Failed Synchronizations when there are any,
     then the Watched Folders. -->
<div data-testid="sync-view">
  <section class="rounded-xl border border-border bg-sheet shadow-card" data-testid="account-header">
    <div class="flex flex-wrap items-center gap-x-3 gap-y-1.5 border-b border-border px-4 py-3">
      <p class="min-w-0 flex-1 truncate font-mono text-[0.8rem] text-muted" data-testid="account-instance">
        {account.instanceUrl}
      </p>
      <div class="flex flex-wrap gap-1.5">
        {#if instance.info?.kind === "paperlessNgx"}
          <span
            class="rounded-full border border-border bg-surface-2 px-2 py-0.5 text-[0.72rem] font-medium text-muted"
            data-testid="account-mode"
          >
            {instance.info.version
              ? $_("main_kind_ngx", { values: { version: instance.info.version } })
              : $_("main_kind_ngx_unknown")}
          </span>
        {:else if instance.info?.archiveMode === "builtin"}
          <span
            class="rounded-full border border-border bg-surface-2 px-2 py-0.5 text-[0.72rem] font-medium text-muted"
            data-testid="account-mode"
          >
            {$_("main_mode_builtin")}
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
    <div class="px-4 py-3.5">
      <SyncStatusPanel controller={syncStatus} instanceUrl={account.instanceUrl} instanceKind={account.kind} {onSignInAgain} />
    </div>
  </section>
  <ProblemsSection controller={problems} />
  <WatchedFoldersSection controller={folders} instanceKind={account.kind} />
</div>
