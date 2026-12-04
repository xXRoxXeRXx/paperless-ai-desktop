<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import Sparkles from "lucide-svelte/icons/sparkles";
  import { _ } from "svelte-i18n";
  import type { UpdateController } from "./update-controller.svelte";

  // Ported from Lymic's UpdateDialog.svelte, in the look of the web UI's Modal.
  let { controller }: { controller: UpdateController } = $props();

  let laterButton = $state<HTMLButtonElement | null>(null);

  $effect(() => {
    laterButton?.focus();
  });

  function keydown(event: KeyboardEvent) {
    if (event.key === "Escape" && !controller.installing) {
      event.preventDefault();
      controller.later();
    }
  }

  const update = $derived(controller.available);
</script>

<svelte:window onkeydown={keydown} />

{#if update}
  <div class="fixed inset-0 z-50 flex items-center justify-center p-6">
    <div
      class="animate-backdrop absolute inset-0 bg-[rgb(10_10_20/0.35)] backdrop-blur-[3px] dark:bg-black/60"
      aria-hidden="true"
    ></div>
    <div
      class="animate-pop relative flex max-h-full w-full max-w-md flex-col rounded-3xl border border-border bg-surface shadow-pop"
      role="dialog"
      aria-modal="true"
      aria-labelledby="update-title"
      aria-describedby="update-version"
      data-testid="update-dialog"
    >
      <div class="min-h-0 overflow-y-auto px-6 pt-5 pb-4">
        <div class="flex items-center gap-3">
          <div class="grid size-9 shrink-0 place-items-center rounded-xl bg-accent-soft text-accent-text" aria-hidden="true">
            <Sparkles class="size-4.5" />
          </div>
          <div class="min-w-0">
            <h2 id="update-title" class="text-base font-semibold tracking-tight text-fg">{$_("update_title")}</h2>
            <p id="update-version" class="text-[0.83rem] text-muted">
              {$_("update_version", { values: { version: update.version } })}
            </p>
          </div>
        </div>

        {#if update.notes}
          <div class="mt-4 rounded-xl border border-border bg-surface-2/70 px-4 py-3" data-testid="update-notes">
            <p class="text-[0.8rem] font-semibold text-fg">{$_("update_notes")}</p>
            <p class="mt-1.5 max-h-48 overflow-y-auto text-[0.83rem] leading-relaxed whitespace-pre-wrap text-muted">
              {update.notes}
            </p>
          </div>
        {/if}

        <div class="mt-4 text-[0.83rem]" aria-live="polite">
          {#if controller.installState === "preparing"}
            <p class="flex items-center gap-2 text-muted">
              <LoaderCircle class="size-4 shrink-0 animate-spin text-accent-text" aria-hidden="true" />
              {$_("update_preparing")}
            </p>
          {:else if controller.installState === "downloading"}
            <p class="text-muted">
              {$_("update_downloading")}{controller.progress === null ? "" : ` ${controller.progress} %`}
            </p>
            {#if controller.progress !== null}
              <div
                class="mt-2 h-1.5 overflow-hidden rounded-full bg-surface-3"
                role="progressbar"
                aria-label={$_("update_downloading")}
                aria-valuemin="0"
                aria-valuemax="100"
                aria-valuenow={controller.progress}
              >
                <div class="h-full rounded-full bg-accent transition-[width] duration-300" style="width: {controller.progress}%"></div>
              </div>
            {/if}
          {:else if controller.installState === "installing"}
            <p class="flex items-center gap-2 text-muted">
              <LoaderCircle class="size-4 shrink-0 animate-spin text-accent-text" aria-hidden="true" />
              {$_("update_installing")}
            </p>
          {:else if controller.installState === "error"}
            <div class="alert alert-danger" role="alert" data-testid="update-error">
              <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
              <div class="min-w-0 flex-1 font-medium text-fg">
                {controller.installError === "uploadsRunning" ? $_("update_error_uploads") : $_("update_error_install")}
              </div>
            </div>
          {:else}
            <p class="hint">{$_("update_sync_hint")}</p>
          {/if}
        </div>
      </div>
      <div class="flex justify-end gap-2 rounded-b-3xl border-t border-border bg-surface-2/70 px-6 py-3.5">
        <button
          class="btn btn-ghost"
          type="button"
          disabled={controller.installing}
          bind:this={laterButton}
          onclick={() => controller.later()}
        >
          {$_("update_later")}
        </button>
        <button class="btn btn-primary" type="button" disabled={controller.installing} onclick={() => controller.install()}>
          {#if controller.installing}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
          {controller.installState === "error" ? $_("update_retry") : $_("update_install")}
        </button>
      </div>
    </div>
  </div>
{/if}
