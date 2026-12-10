<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import Copy from "lucide-svelte/icons/copy";
  import ExternalLink from "lucide-svelte/icons/external-link";
  import FileUp from "lucide-svelte/icons/file-up";
  import FileX from "lucide-svelte/icons/file-x";
  import History from "lucide-svelte/icons/history";
  import X from "lucide-svelte/icons/x";
  import { onMount } from "svelte";
  import { _, locale } from "svelte-i18n";
  import FailureReasonText from "../sync/FailureReasonText.svelte";
  import { reasonView } from "../sync/failure-reason";
  import type { ActivityKind, InstanceKind } from "../tauri/desktop-adapter";
  import {
    fileNameOf,
    formatOccurredAt,
    locationOf,
    type ActivityController,
    type ActivityError,
  } from "./activity-controller.svelte";

  let { controller, instanceKind }: { controller: ActivityController; instanceKind: InstanceKind } = $props();

  const ngx = $derived(instanceKind === "paperlessNgx");

  onMount(() => {
    void controller.load();
    return controller.watch();
  });

  const KINDS: Record<ActivityKind, { label: string; icon: typeof FileUp; tone: string }> = {
    uploaded: { label: "activity_kind_uploaded", icon: FileUp, tone: "bg-success-soft text-success" },
    duplicate: { label: "activity_kind_duplicate", icon: Copy, tone: "bg-info-soft text-info" },
    versionUploaded: { label: "activity_kind_version_uploaded", icon: History, tone: "bg-accent-soft text-accent-text" },
    failed: { label: "activity_kind_failed", icon: FileX, tone: "bg-danger-soft text-danger" },
  };

  function errorText(error: ActivityError): string {
    return error.kind === "loadFailed"
      ? $_("activity_load_failed")
      : $_("activity_open_failed", { values: { message: error.message } });
  }
</script>

<section class="mt-8" aria-labelledby="activity-title" data-testid="activity">
  <div class="flex items-baseline justify-between gap-3">
    <h2 id="activity-title" class="text-[15px] font-semibold tracking-tight text-fg">{$_("activity_title")}</h2>
    {#if controller.items.length > 0}
      <span class="text-[0.75rem] text-muted tabular-nums" data-testid="activity-showing">
        {$_("activity_showing", { values: { shown: controller.visible.length, total: controller.items.length } })}
      </span>
    {/if}
  </div>
  <p class="mt-1 text-[0.83rem] text-muted">{$_("activity_intro")}</p>

  {#if controller.error}
    <div class="alert alert-danger mt-3" role="alert" data-testid="activity-error">
      <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="min-w-0 flex-1 font-medium break-words text-fg">{errorText(controller.error)}</div>
      <button
        class="-m-1 shrink-0 rounded-md p-1 text-muted hover:bg-surface-3/70 hover:text-fg"
        type="button"
        aria-label={$_("activity_dismiss")}
        onclick={() => controller.dismissError()}
      >
        <X class="size-4" aria-hidden="true" />
      </button>
    </div>
  {/if}

  {#if controller.loaded && controller.items.length === 0 && controller.error?.kind !== "loadFailed"}
    <p
      class="mt-3 rounded-xl border border-dashed border-border-strong bg-sheet/60 px-4 py-6 text-center text-[0.85rem] text-muted"
      data-testid="activity-empty"
    >
      {$_("activity_empty")}
    </p>
  {:else if controller.items.length > 0}
    <ul class="mt-3 divide-y divide-border overflow-hidden rounded-xl border border-border bg-sheet shadow-card">
      {#each controller.visible as entry (entry.id)}
        {@const kind = KINDS[entry.kind]}
        {@const fileName = fileNameOf(entry)}
        <li class="flex items-start gap-3 px-4 py-3" data-testid="activity-entry" data-kind={entry.kind}>
          <div class="mt-0.5 grid size-8 shrink-0 place-items-center rounded-lg {kind.tone}" aria-hidden="true">
            <kind.icon class="size-4" />
          </div>
          <div class="min-w-0 flex-1">
            <div class="flex min-w-0 items-baseline justify-between gap-3">
              <p class="min-w-0 truncate text-[0.88rem] font-semibold text-fg" title={entry.relativePath} data-testid="activity-file">
                {fileName}
              </p>
              <time
                class="shrink-0 text-[0.75rem] text-muted tabular-nums"
                datetime={new Date(entry.occurredAt).toISOString()}
                data-testid="activity-time"
              >
                {formatOccurredAt(entry.occurredAt, $locale ?? "en")}
              </time>
            </div>
            <p class="mt-0.5 flex min-w-0 flex-wrap items-baseline gap-x-2 text-[0.78rem] text-muted">
              <span class="font-medium {entry.kind === 'failed' ? 'text-danger' : 'text-fg'}" data-testid="activity-kind">
                {$_(kind.label)}
              </span>
              {#if entry.documentId !== null}
                <span class="tabular-nums">{$_("activity_document", { values: { id: entry.documentId } })}</span>
              {/if}
            </p>
            <p class="truncate font-mono text-[0.75rem] text-faint" title={locationOf(entry)}>{locationOf(entry)}</p>
            {#if ngx && entry.duplicateCopyDocumentId != null}
              <p class="mt-1 text-[0.8rem] leading-relaxed break-words text-fg" data-testid="activity-duplicate-copy">
                {$_("activity_duplicate_copy", { values: { id: entry.duplicateCopyDocumentId } })}
                <button
                  class="link-button"
                  type="button"
                  onclick={() => controller.openCopy(entry)}
                  data-testid="activity-open-copy"
                >
                  {$_("activity_open_copy", { values: { id: entry.duplicateCopyDocumentId } })}
                </button>
              </p>
            {/if}
            {#if reasonView(entry.reason)}
              <p class="mt-1 text-[0.8rem] leading-relaxed break-words text-fg" data-testid="activity-reason">
                <FailureReasonText reason={entry.reason} />
              </p>
            {/if}
          </div>
          {#if entry.documentId !== null}
            <button
              class="btn btn-ghost shrink-0 self-center"
              type="button"
              onclick={() => controller.open(entry)}
              aria-label={$_(ngx ? "activity_open_file_ngx" : "activity_open_file", { values: { file: fileName } })}
              title={$_(ngx ? "activity_open_ngx" : "activity_open")}
              data-testid="activity-open"
            >
              <ExternalLink class="size-4" aria-hidden="true" />
              <span class="max-sm:sr-only">{$_(ngx ? "activity_open_ngx" : "activity_open")}</span>
            </button>
          {/if}
        </li>
      {/each}
    </ul>
    {#if controller.hasMore}
      <div class="mt-3 flex justify-center">
        <button class="btn btn-secondary" type="button" onclick={() => controller.showMore()} data-testid="activity-more">
          {$_("activity_show_more")}
        </button>
      </div>
    {/if}
  {/if}
</section>
