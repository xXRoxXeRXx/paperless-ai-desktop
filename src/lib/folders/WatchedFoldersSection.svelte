<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import Folder from "lucide-svelte/icons/folder";
  import FolderPlus from "lucide-svelte/icons/folder-plus";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import Settings from "lucide-svelte/icons/settings";
  import Trash2 from "lucide-svelte/icons/trash-2";
  import Unplug from "lucide-svelte/icons/unplug";
  import X from "lucide-svelte/icons/x";
  import { onMount } from "svelte";
  import { _, number } from "svelte-i18n";
  import { instanceNameKey } from "../instance/instance-name";
  import type { InstanceKind, StateCounts } from "../tauri/desktop-adapter";
  import AddFolderDialog from "./AddFolderDialog.svelte";
  import FolderSettingsDialog from "./FolderSettingsDialog.svelte";
  import RemoveFolderDialog from "./RemoveFolderDialog.svelte";
  import SharedFoldersDialog from "./SharedFoldersDialog.svelte";
  import type { WatchedFoldersController } from "./watched-folders-controller.svelte";

  let { controller, instanceKind }: { controller: WatchedFoldersController; instanceKind: InstanceKind } = $props();

  const instance = $derived($_(instanceNameKey(instanceKind)));

  onMount(() => {
    void controller.load();
    return controller.watchChanges();
  });

  const COUNTS: { key: keyof StateCounts; label: string; dot: string }[] = [
    { key: "synchronized", label: "folders_count_synchronized", dot: "bg-success" },
    { key: "duplicate", label: "folders_count_duplicate", dot: "bg-info" },
    { key: "failed", label: "folders_count_failed", dot: "bg-danger" },
    { key: "pending", label: "folders_count_pending", dot: "bg-warn" },
  ];
</script>

<section class="mt-6" aria-labelledby="watched-folders-title" data-testid="watched-folders">
  <div class="flex items-center justify-between gap-3">
    <h2 id="watched-folders-title" class="text-[15px] font-semibold tracking-tight text-fg">{$_("folders_title")}</h2>
    <button
      class="btn btn-primary"
      type="button"
      disabled={controller.adding}
      onclick={() => controller.add($_("folders_picker_title"))}
    >
      {#if controller.adding}
        <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
      {:else}
        <FolderPlus class="size-4" aria-hidden="true" />
      {/if}
      {$_("folders_add")}
    </button>
  </div>

  {#if controller.problemMessage}
    {@const message = controller.problemMessage}
    <div class="alert alert-danger mt-3" role="alert" data-testid="folders-problem">
      <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="min-w-0 flex-1 font-medium break-words text-fg">{$_(message.key, { values: message.values })}</div>
      <button
        class="-m-1 shrink-0 rounded-md p-1 text-muted hover:bg-surface-3/70 hover:text-fg"
        type="button"
        aria-label={$_("folders_dismiss")}
        onclick={() => controller.dismissProblem()}
      >
        <X class="size-4" aria-hidden="true" />
      </button>
    </div>
  {/if}

  {#if !controller.loaded}
    <div class="mt-3 h-20 rounded-xl border border-border bg-sheet" aria-busy="true"></div>
  {:else if controller.folders.length === 0}
    <div class="mt-3 rounded-xl border border-dashed border-border-strong bg-sheet px-5 py-8 text-center" data-testid="folders-empty">
      <Folder class="mx-auto size-6 text-faint" aria-hidden="true" />
      <p class="mx-auto mt-2 max-w-sm text-sm leading-relaxed text-muted">{$_("folders_empty", { values: { instance } })}</p>
    </div>
  {:else}
    <ul class="mt-3 divide-y divide-border overflow-hidden rounded-xl border border-border bg-sheet">
      {#each controller.folders as folder (folder.id)}
        <li class="flex items-start gap-3 p-4" data-testid="watched-folder">
          <div
            class="grid size-9 shrink-0 place-items-center rounded-lg {folder.available
              ? 'bg-accent-soft text-accent-text'
              : 'bg-surface-3 text-faint'}"
            aria-hidden="true"
          >
            {#if folder.available}
              <Folder class="size-[18px]" />
            {:else}
              <Unplug class="size-[18px]" />
            {/if}
          </div>
          <div class="min-w-0 flex-1">
            <div class="flex min-w-0 items-center gap-2">
              <p
                class="min-w-0 truncate text-[0.83rem] font-medium {folder.available ? 'text-fg' : 'text-muted'}"
                title={folder.path}
                data-testid="folder-path"
              >
                {folder.path}
              </p>
              {#if !folder.available}
                <span
                  class="shrink-0 rounded-full border border-warn/15 bg-warn-soft px-2 py-0.5 text-[0.72rem] font-medium text-warn"
                  data-testid="folder-not-available"
                >
                  {$_("folders_not_available")}
                </span>
              {/if}
            </div>
            {#if !folder.available}
              <p class="mt-1 text-[0.8rem] leading-relaxed text-muted" data-testid="folder-not-available-hint">
                {$_("folders_not_available_hint")}
              </p>
            {/if}
            <dl class="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-[0.8rem]">
              {#each COUNTS as count (count.key)}
                <div class="flex items-center gap-1.5" data-testid="folder-count-{count.key}">
                  <span class="status-dot {count.dot}" aria-hidden="true"></span>
                  <dt class="text-muted">{$_(count.label)}</dt>
                  <dd class="font-medium text-fg tabular-nums">{$number(folder.counts[count.key])}</dd>
                </div>
              {/each}
            </dl>
            {#if folder.tag}
              <p class="mt-1.5 text-[0.8rem] break-words text-muted" data-testid="folder-tag">
                {$_("folder_tag_value", { values: { tag: folder.tag } })}
              </p>
              {#if folder.tagRefused}
                <p class="mt-0.5 text-[0.8rem] leading-relaxed text-warn" data-testid="folder-tag-refused">
                  {$_("folder_tag_not_set", { values: { instance } })}
                </p>
              {/if}
            {/if}
            {#if folder.exclusionPatterns.length > 0}
              <p class="mt-1.5 text-[0.8rem] text-muted" data-testid="folder-exclusions">
                {$_("exclusions_count", { values: { count: folder.exclusionPatterns.length } })}
              </p>
            {/if}
          </div>
          <div class="flex shrink-0 gap-1">
            <button
              class="btn btn-ghost w-9 px-0"
              type="button"
              title={$_("folder_settings_title")}
              aria-label={$_("folder_settings_label", { values: { path: folder.path } })}
              aria-haspopup="dialog"
              onclick={() => controller.openSettings(folder.id)}
            >
              <Settings class="size-4" aria-hidden="true" />
            </button>
            <button
              class="btn btn-ghost w-9 px-0"
              type="button"
              title={$_("folders_remove")}
              aria-label={$_("folders_remove_label", { values: { path: folder.path } })}
              aria-haspopup="dialog"
              onclick={() => controller.askRemove(folder)}
            >
              <Trash2 class="size-4" aria-hidden="true" />
            </button>
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</section>

{#if controller.editedFolder}
  <FolderSettingsDialog {controller} folder={controller.editedFolder} {instance} />
{/if}

{#if controller.sharedCandidate}
  <SharedFoldersDialog
    shared={controller.sharedCandidate.shared}
    {instanceKind}
    confirmLabel={$_("shared_folders_add")}
    busy={controller.adding}
    onConfirm={() => controller.confirmShared()}
    onCancel={() => controller.cancelShared()}
  />
{/if}

{#if controller.addCandidate !== null}
  <AddFolderDialog {controller} path={controller.addCandidate} {instance} />
{/if}

{#if controller.removalCandidate}
  <RemoveFolderDialog
    folder={controller.removalCandidate}
    {instance}
    busy={controller.removing}
    onConfirm={() => controller.confirmRemove()}
    onCancel={() => controller.cancelRemove()}
  />
{/if}
