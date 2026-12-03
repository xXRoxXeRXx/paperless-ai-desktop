<script lang="ts">
  import Info from "lucide-svelte/icons/info";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import { _ } from "svelte-i18n";

  /** The Paperless-ngx setting that keeps duplicates out of the archive. */
  const SETTING = "PAPERLESS_CONSUMER_DELETE_DUPLICATES=true";

  let {
    path,
    busy,
    onConfirm,
    onCancel,
  }: { path: string; busy: boolean; onConfirm: (dontShowAgain: boolean) => void; onCancel: () => void } = $props();

  let dontShowAgain = $state(false);
  let cancelButton = $state<HTMLButtonElement | null>(null);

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
    class="animate-pop relative w-full max-w-md rounded-3xl border border-border bg-surface shadow-pop"
    role="alertdialog"
    aria-modal="true"
    aria-labelledby="companion-warning-title"
    aria-describedby="companion-warning-text"
    data-testid="companion-warning-dialog"
  >
    <div class="px-6 pt-5 pb-4">
      <div class="flex items-start gap-3">
        <div class="grid size-8 shrink-0 place-items-center rounded-full bg-info-soft text-info" aria-hidden="true">
          <Info class="size-4" />
        </div>
        <div class="min-w-0 flex-1">
          <h2 id="companion-warning-title" class="text-base font-semibold tracking-tight text-fg">
            {$_("companion_warning_title")}
          </h2>
          <p class="mt-1 font-mono text-[0.8rem] break-all text-muted" data-testid="companion-warning-path">{path}</p>
        </div>
      </div>
      <div id="companion-warning-text" class="mt-4 space-y-3 text-sm leading-relaxed text-muted">
        <p>{$_("companion_warning_text")}</p>
        <p>{$_("companion_warning_hint")}</p>
        <code
          class="block rounded-lg border border-border bg-surface-2 px-3 py-2 font-mono text-[0.8rem] break-all text-fg select-all"
          data-testid="companion-warning-setting">{SETTING}</code
        >
      </div>
      <label class="mt-4 flex items-center gap-2 text-sm text-fg">
        <input class="size-4 accent-[var(--accent)]" type="checkbox" bind:checked={dontShowAgain} disabled={busy} />
        {$_("companion_warning_dont_show")}
      </label>
    </div>
    <div class="flex justify-end gap-2 rounded-b-3xl border-t border-border bg-surface-2/70 px-6 py-3.5">
      <button class="btn btn-ghost" type="button" disabled={busy} bind:this={cancelButton} onclick={onCancel}>
        {$_("companion_warning_cancel")}
      </button>
      <button class="btn btn-primary" type="button" disabled={busy} onclick={() => onConfirm(dontShowAgain)}>
        {#if busy}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
        {$_("companion_warning_confirm")}
      </button>
    </div>
  </div>
</div>
