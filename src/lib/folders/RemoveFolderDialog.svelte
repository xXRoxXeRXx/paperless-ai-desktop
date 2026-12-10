<script lang="ts">
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import { _ } from "svelte-i18n";
  import type { WatchedFolder } from "../tauri/desktop-adapter";

  let {
    folder,
    instance,
    busy,
    onConfirm,
    onCancel,
  }: {
    folder: WatchedFolder;
    /** The product name of the Instance, e.g. "Paperless-ngx". */
    instance: string;
    busy: boolean;
    onConfirm: () => void;
    onCancel: () => void;
  } = $props();

  let cancelButton = $state<HTMLButtonElement | null>(null);

  // Keeping the folder is the safe answer, so it has the focus.
  $effect(() => {
    cancelButton?.focus();
  });

  function keydown(event: KeyboardEvent) {
    if (event.key === "Escape" && !busy) {
      event.preventDefault();
      onCancel();
    }
  }
</script>

<svelte:window onkeydown={keydown} />

<div class="fixed inset-0 z-50 flex items-center justify-center p-6">
  <div class="animate-backdrop absolute inset-0 bg-[rgb(10_10_20/0.35)] backdrop-blur-[3px] dark:bg-black/60" aria-hidden="true"></div>
  <div
    class="animate-pop relative w-full max-w-sm rounded-3xl border border-border bg-surface shadow-pop"
    role="alertdialog"
    aria-modal="true"
    aria-labelledby="remove-folder-title"
    aria-describedby="remove-folder-text"
    data-testid="remove-folder-dialog"
  >
    <div class="px-6 pt-5 pb-4">
      <h2 id="remove-folder-title" class="text-base font-semibold tracking-tight text-fg">{$_("folders_remove_title")}</h2>
      <p class="mt-2 font-mono text-[0.8rem] break-all text-fg">{folder.path}</p>
      <p id="remove-folder-text" class="mt-3 text-sm leading-relaxed text-muted">{$_("folders_remove_text", { values: { instance } })}</p>
    </div>
    <div class="flex justify-end gap-2 rounded-b-3xl border-t border-border bg-surface-2/70 px-6 py-3.5">
      <button class="btn btn-ghost" type="button" disabled={busy} bind:this={cancelButton} onclick={onCancel}>
        {$_("folders_remove_cancel")}
      </button>
      <button class="btn btn-danger" type="button" disabled={busy} onclick={onConfirm}>
        {#if busy}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
        {$_("folders_remove_confirm")}
      </button>
    </div>
  </div>
</div>
