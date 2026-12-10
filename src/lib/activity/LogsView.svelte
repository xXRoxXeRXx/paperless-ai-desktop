<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import FolderOpen from "lucide-svelte/icons/folder-open";
  import { _ } from "svelte-i18n";
  import type { InstanceKind } from "../tauri/desktop-adapter";
  import ActivitySection from "./ActivitySection.svelte";
  import type { ActivityController } from "./activity-controller.svelte";
  import type { LogsController } from "./logs-controller.svelte";

  let {
    activity,
    logs,
    instanceKind,
  }: { activity: ActivityController; logs: LogsController; instanceKind: InstanceKind } = $props();
</script>

<!-- Logs: the Activity of the Synchronization, and the application log files on disk. -->
<div data-testid="logs-view">
  <section class="rounded-xl border border-border bg-sheet shadow-card" aria-labelledby="logs-files" data-testid="logs-files">
    <div class="flex flex-wrap items-center gap-3 px-4 py-3">
      <div class="min-w-0 flex-1 basis-64">
        <h2 id="logs-files" class="text-[0.88rem] font-medium text-fg">{$_("logs_files")}</h2>
        <p class="hint mt-0.5" data-testid="logs-files-hint">
          {$_(instanceKind === "paperlessNgx" ? "logs_files_hint_ngx" : "logs_files_hint")}
        </p>
      </div>
      <button class="btn btn-secondary" type="button" onclick={() => logs.openFolder()} data-testid="logs-open-folder">
        <FolderOpen class="size-4" aria-hidden="true" />
        {$_("logs_files_open")}
      </button>
    </div>
  </section>
  {#if logs.folderFailed}
    <div class="alert alert-danger mt-3" role="alert" data-testid="logs-folder-failed">
      <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="min-w-0 flex-1 font-medium text-fg">{$_("logs_files_failed")}</div>
    </div>
  {/if}
  <ActivitySection controller={activity} {instanceKind} />
</div>
