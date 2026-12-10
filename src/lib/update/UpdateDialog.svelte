<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import Sparkles from "lucide-svelte/icons/sparkles";
  import { _ } from "svelte-i18n";
  import Modal from "../ui/Modal.svelte";
  import type { UpdateController } from "./update-controller.svelte";

  // Ported from Lymic's UpdateDialog.svelte, in the look of the web UI's Modal.
  let { controller }: { controller: UpdateController } = $props();

  const update = $derived(controller.available);
</script>

{#if update}
  <Modal size="md" busy={controller.installing} onCancel={() => controller.later()} describedBy="update-version" testid="update-dialog">
    {#snippet icon()}
      <div class="grid size-9 shrink-0 place-items-center rounded-xl bg-accent-soft text-accent-text" aria-hidden="true">
        <Sparkles class="size-4.5" />
      </div>
    {/snippet}
    {#snippet title()}{$_("update_title")}{/snippet}
    {#snippet subtitle()}
      <p id="update-version" class="text-[0.83rem] text-muted">
        {$_("update_version", { values: { version: update.version } })}
      </p>
    {/snippet}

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
    {#snippet footer()}
      <button
        class="btn btn-ghost"
        type="button"
        disabled={controller.installing}
        data-autofocus
        onclick={() => controller.later()}
      >
        {$_("update_later")}
      </button>
      <button class="btn btn-primary" type="button" disabled={controller.installing} onclick={() => controller.install()}>
        {#if controller.installing}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
        {controller.installState === "error" ? $_("update_retry") : $_("update_install")}
      </button>
    {/snippet}
  </Modal>
{/if}
