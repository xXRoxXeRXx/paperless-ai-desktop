<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import Folder from "lucide-svelte/icons/folder";
  import FolderPlus from "lucide-svelte/icons/folder-plus";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import Trash2 from "lucide-svelte/icons/trash-2";
  import X from "lucide-svelte/icons/x";
  import { onMount } from "svelte";
  import { _ } from "svelte-i18n";
  import type { AddFolderRefusal, StateCounts } from "../tauri/desktop-adapter";
  import CompanionWarningDialog from "./CompanionWarningDialog.svelte";
  import RemoveFolderDialog from "./RemoveFolderDialog.svelte";
  import type { FolderProblem, WatchedFoldersController } from "./watched-folders-controller.svelte";

  let { controller }: { controller: WatchedFoldersController } = $props();

  onMount(() => {
    void controller.load();
  });

  const COUNTS: { key: keyof StateCounts; label: string; dot: string }[] = [
    { key: "synchronized", label: "folders_count_synchronized", dot: "bg-success" },
    { key: "duplicate", label: "folders_count_duplicate", dot: "bg-info" },
    { key: "failed", label: "folders_count_failed", dot: "bg-danger" },
    { key: "pending", label: "folders_count_pending", dot: "bg-warn" },
  ];

  const REFUSAL_KEYS: Record<AddFolderRefusal["kind"], string> = {
    invalidPath: "folders_refused_invalid_path",
    notFound: "folders_refused_not_found",
    notADirectory: "folders_refused_not_a_directory",
    unreadable: "folders_refused_unreadable",
    alreadyWatched: "folders_refused_already_watched",
    insideWatchedFolder: "folders_refused_inside",
    containsWatchedFolder: "folders_refused_contains",
    database: "folders_refused_database",
  };

  function problemText(problem: FolderProblem): string {
    switch (problem.kind) {
      case "refused":
        return $_(REFUSAL_KEYS[problem.refusal.kind], { values: { ...problem.refusal } });
      case "loadFailed":
        return $_("folders_load_failed");
      case "addFailed":
        return $_("folders_add_failed");
      case "removeFailed":
        return $_("folders_remove_failed");
    }
  }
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

  {#if controller.problem}
    <div class="alert alert-danger mt-3" role="alert" data-testid="folders-problem">
      <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="min-w-0 flex-1 font-medium break-words text-fg">{problemText(controller.problem)}</div>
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
      <p class="mx-auto mt-2 max-w-sm text-sm leading-relaxed text-muted">{$_("folders_empty")}</p>
    </div>
  {:else}
    <ul class="mt-3 divide-y divide-border overflow-hidden rounded-xl border border-border bg-sheet shadow-card">
      {#each controller.folders as folder (folder.id)}
        <li class="flex items-start gap-3 p-4" data-testid="watched-folder">
          <div class="grid size-9 shrink-0 place-items-center rounded-lg bg-accent-soft text-accent-text" aria-hidden="true">
            <Folder class="size-[18px]" />
          </div>
          <div class="min-w-0 flex-1">
            <p class="truncate font-mono text-[0.83rem] font-medium text-fg" title={folder.path} data-testid="folder-path">
              {folder.path}
            </p>
            <dl class="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-[0.8rem]">
              {#each COUNTS as count (count.key)}
                <div class="flex items-center gap-1.5" data-testid="folder-count-{count.key}">
                  <span class="status-dot {count.dot}" aria-hidden="true"></span>
                  <dt class="text-muted">{$_(count.label)}</dt>
                  <dd class="font-medium text-fg tabular-nums">{folder.counts[count.key]}</dd>
                </div>
              {/each}
            </dl>
          </div>
          <button
            class="btn btn-ghost shrink-0"
            type="button"
            aria-label={$_("folders_remove_label", { values: { path: folder.path } })}
            onclick={() => controller.askRemove(folder)}
          >
            <Trash2 class="size-4" aria-hidden="true" />
            {$_("folders_remove")}
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</section>

{#if controller.companionWarning}
  <CompanionWarningDialog
    path={controller.companionWarning.path}
    busy={controller.adding}
    onConfirm={(dontShowAgain) => controller.confirmCompanionWarning(dontShowAgain)}
    onCancel={() => controller.cancelCompanionWarning()}
  />
{/if}

{#if controller.removalCandidate}
  <RemoveFolderDialog
    folder={controller.removalCandidate}
    busy={controller.removing}
    onConfirm={() => controller.confirmRemove()}
    onCancel={() => controller.cancelRemove()}
  />
{/if}
