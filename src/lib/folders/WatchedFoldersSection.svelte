<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import Folder from "lucide-svelte/icons/folder";
  import FolderPlus from "lucide-svelte/icons/folder-plus";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import Trash2 from "lucide-svelte/icons/trash-2";
  import Unplug from "lucide-svelte/icons/unplug";
  import ChevronDown from "lucide-svelte/icons/chevron-down";
  import Plus from "lucide-svelte/icons/plus";
  import X from "lucide-svelte/icons/x";
  import { onMount } from "svelte";
  import { _ } from "svelte-i18n";
  import type { AddFolderRefusal, ExclusionRefusal, StateCounts } from "../tauri/desktop-adapter";
  import CompanionWarningDialog from "./CompanionWarningDialog.svelte";
  import RemoveFolderDialog from "./RemoveFolderDialog.svelte";
  import type { FolderProblem, PatternProblem, WatchedFoldersController } from "./watched-folders-controller.svelte";

  let { controller }: { controller: WatchedFoldersController } = $props();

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

  const PATTERN_REFUSAL_KEYS: Record<ExclusionRefusal["kind"], string> = {
    notRelative: "exclusions_refused_not_relative",
    negation: "exclusions_refused_negation",
    invalidGlob: "exclusions_refused_invalid_glob",
    folderNotFound: "exclusions_refused_folder_not_found",
    database: "exclusions_refused_database",
  };

  function patternProblemText(problem: PatternProblem): string {
    if (problem.kind === "saveFailed") return $_("exclusions_save_failed");
    return $_(PATTERN_REFUSAL_KEYS[problem.refusal.kind], { values: { ...problem.refusal } });
  }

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
                class="min-w-0 truncate font-mono text-[0.83rem] font-medium {folder.available ? 'text-fg' : 'text-muted'}"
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
                  <dd class="font-medium text-fg tabular-nums">{folder.counts[count.key]}</dd>
                </div>
              {/each}
            </dl>
            <button
              class="link-button mt-2 inline-flex items-center gap-1"
              type="button"
              aria-expanded={controller.editingPatternsOf === folder.id}
              aria-controls="exclusions-{folder.id}"
              onclick={() => controller.toggleExclusions(folder.id)}
            >
              {$_("exclusions_toggle", { values: { count: folder.exclusionPatterns.length } })}
              <ChevronDown
                class="size-3.5 transition-transform {controller.editingPatternsOf === folder.id ? 'rotate-180' : ''}"
                aria-hidden="true"
              />
            </button>
            {#if controller.editingPatternsOf === folder.id}
              <div
                id="exclusions-{folder.id}"
                class="mt-3 rounded-lg border border-border bg-surface-2/60 p-3"
                data-testid="exclusions-editor"
              >
                <h3 class="text-[0.8rem] font-semibold text-fg">{$_("exclusions_title")}</h3>
                {#if folder.exclusionPatterns.length === 0}
                  <p class="mt-1 text-[0.8rem] text-muted" data-testid="exclusions-none">{$_("exclusions_none")}</p>
                {:else}
                  <ul class="mt-2 flex flex-wrap gap-1.5">
                    {#each folder.exclusionPatterns as pattern (pattern)}
                      <li
                        class="inline-flex items-center gap-1 rounded-md border border-border bg-surface py-0.5 pr-0.5 pl-2 font-mono text-[0.78rem] text-fg"
                        data-testid="exclusion-pattern"
                      >
                        {pattern}
                        <button
                          class="rounded p-0.5 text-muted hover:bg-surface-3/70 hover:text-fg disabled:opacity-50"
                          type="button"
                          disabled={controller.savingPatterns}
                          aria-label={$_("exclusions_remove_label", { values: { pattern } })}
                          onclick={() => controller.removePattern(pattern)}
                        >
                          <X class="size-3.5" aria-hidden="true" />
                        </button>
                      </li>
                    {/each}
                  </ul>
                {/if}
                <form
                  class="mt-3 flex gap-2"
                  onsubmit={(event) => {
                    event.preventDefault();
                    void controller.addPattern();
                  }}
                >
                  <label class="sr-only" for="exclusion-input-{folder.id}">{$_("exclusions_input_label")}</label>
                  <input
                    id="exclusion-input-{folder.id}"
                    class="input h-9 flex-1 font-mono text-[0.8rem]"
                    type="text"
                    placeholder="*.draft.pdf"
                    autocapitalize="off"
                    autocomplete="off"
                    spellcheck="false"
                    aria-describedby="exclusion-hint-{folder.id}"
                    bind:value={controller.patternDraft}
                  />
                  <button
                    class="btn btn-secondary h-9"
                    type="submit"
                    disabled={controller.savingPatterns || controller.patternDraft.trim() === ""}
                  >
                    {#if controller.savingPatterns}
                      <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
                    {:else}
                      <Plus class="size-4" aria-hidden="true" />
                    {/if}
                    {$_("exclusions_add")}
                  </button>
                </form>
                {#if controller.patternProblem}
                  <p class="mt-2 text-[0.8rem] font-medium text-danger" role="alert" data-testid="exclusions-problem">
                    {patternProblemText(controller.patternProblem)}
                  </p>
                {/if}
                <p class="hint" id="exclusion-hint-{folder.id}">{$_("exclusions_hint")}</p>
              </div>
            {/if}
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
