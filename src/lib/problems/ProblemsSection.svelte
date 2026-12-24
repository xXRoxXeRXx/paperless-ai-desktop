<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import FileX from "lucide-svelte/icons/file-x";
  import FolderOpen from "lucide-svelte/icons/folder-open";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import RotateCw from "lucide-svelte/icons/rotate-cw";
  import X from "lucide-svelte/icons/x";
  import { _, locale } from "svelte-i18n";
  import FailureReasonText from "../sync/FailureReasonText.svelte";
  import { formatFailedAt, locationOf, type ProblemsController, type ProblemsError } from "./problems-controller.svelte";

  let { controller }: { controller: ProblemsController } = $props();

  function errorText(error: ProblemsError): string {
    switch (error.kind) {
      case "loadFailed":
        return $_("problems_load_failed");
      case "retryFailed":
        return $_("problems_retry_failed");
      case "forgetFailed":
        return $_("problems_forget_failed");
      case "revealNotFound":
        return $_("problems_reveal_not_found", { values: { file: error.fileName } });
      case "revealFailed":
        return $_("problems_reveal_failed", { values: { file: error.fileName, message: error.message } });
    }
  }

  const visible = $derived(controller.items.length > 0 || controller.error !== null);
</script>

<!-- Shown only while there are Failed Synchronizations (or the list could not be read). The Account's
     session loads the list and keeps it up to date. -->
{#if controller.loaded && visible}
  <section class="mt-6" aria-labelledby="problems-title" data-testid="problems">
    <div class="flex items-center justify-between gap-3">
      <h2 id="problems-title" class="flex items-center gap-2 text-[15px] font-semibold tracking-tight text-fg">
        {$_("problems_title")}
        {#if controller.items.length > 0}
          <span
            class="rounded-full border border-danger/15 bg-danger-soft px-2 py-0.5 text-[0.72rem] font-semibold text-danger tabular-nums"
            data-testid="problems-count"
          >
            {controller.items.length}
          </span>
        {/if}
      </h2>
      {#if controller.items.length > 1}
        <button class="btn btn-secondary" type="button" disabled={controller.retryingAll} onclick={() => controller.retryAll()}>
          {#if controller.retryingAll}
            <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
          {:else}
            <RotateCw class="size-4" aria-hidden="true" />
          {/if}
          {$_("problems_retry_all")}
        </button>
      {/if}
    </div>
    {#if controller.items.length > 0}
      <p class="mt-1 text-[0.83rem] text-muted">{$_("problems_intro")}</p>
    {/if}

    {#if controller.error}
      <div class="alert alert-danger mt-3" role="alert" data-testid="problems-error">
        <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        <div class="min-w-0 flex-1 font-medium break-words text-fg">{errorText(controller.error)}</div>
        <button
          class="-m-1 shrink-0 rounded-md p-1 text-muted hover:bg-surface-3/70 hover:text-fg"
          type="button"
          aria-label={$_("problems_dismiss")}
          onclick={() => controller.dismissError()}
        >
          <X class="size-4" aria-hidden="true" />
        </button>
      </div>
    {/if}

    {#if controller.items.length > 0}
      <ul class="mt-3 divide-y divide-border overflow-hidden rounded-xl border border-border bg-sheet">
        {#each controller.items as item (item.id)}
          <li class="flex items-start gap-3 p-4" data-testid="failed-synchronization">
            <div class="grid size-9 shrink-0 place-items-center rounded-lg bg-danger-soft text-danger" aria-hidden="true">
              <FileX class="size-[18px]" />
            </div>
            <div class="min-w-0 flex-1">
              <div class="flex min-w-0 items-baseline justify-between gap-3">
                <p class="min-w-0 truncate text-[0.9rem] font-semibold text-fg" title={item.relativePath} data-testid="failed-file-name">
                  {item.fileName}
                </p>
                <time
                  class="shrink-0 text-[0.75rem] text-muted tabular-nums"
                  datetime={new Date(item.failedAt).toISOString()}
                  data-testid="failed-at"
                >
                  {formatFailedAt(item.failedAt, $locale ?? "en")}
                </time>
              </div>
              <p class="truncate text-[0.78rem] text-muted" title={locationOf(item)} data-testid="failed-folder">
                {locationOf(item)}
              </p>
              <p class="mt-1.5 text-[0.83rem] leading-relaxed break-words text-fg" data-testid="failed-reason">
                <FailureReasonText reason={item.reason} fallback={$_("problems_no_reason")} />
              </p>
              <div class="mt-2.5 flex flex-wrap gap-2">
                <button
                  class="btn btn-secondary"
                  type="button"
                  disabled={controller.isRetrying(item.id)}
                  onclick={() => controller.retry(item.id)}
                  aria-label={$_("problems_retry_file", { values: { file: item.fileName } })}
                >
                  {#if controller.isRetrying(item.id)}
                    <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
                  {:else}
                    <RotateCw class="size-4" aria-hidden="true" />
                  {/if}
                  {$_("problems_retry")}
                </button>
                <button
                  class="btn btn-ghost"
                  type="button"
                  onclick={() => controller.reveal(item)}
                  aria-label={$_("problems_show_file", { values: { file: item.fileName } })}
                >
                  <FolderOpen class="size-4" aria-hidden="true" />
                  {$_("problems_show_in_folder")}
                </button>
                {#if item.watchedFolderId === null}
                  <button
                    class="btn btn-ghost"
                    type="button"
                    disabled={controller.isRetrying(item.id)}
                    onclick={() => controller.forget(item)}
                    aria-label={$_("problems_forget_file", { values: { file: item.fileName } })}
                  >
                    <X class="size-4" aria-hidden="true" />
                    {$_("problems_forget")}
                  </button>
                {/if}
              </div>
            </div>
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}
