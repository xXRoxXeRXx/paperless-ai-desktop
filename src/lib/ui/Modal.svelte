<script lang="ts">
  import type { Snippet } from "svelte";

  // A dialog over the whole window, in the look of the web UI's Modal. Escape cancels unless
  // `busy`; the element marked `data-autofocus` (the safe answer) gets the focus when it opens.
  let {
    title,
    icon,
    subtitle,
    children,
    footer,
    onCancel,
    busy = false,
    role = "dialog",
    size = "sm",
    describedBy,
    testid,
  }: {
    /** The heading; it labels the dialog. */
    title: Snippet;
    /** Shown left of the heading. */
    icon?: Snippet;
    /** A line under the heading. */
    subtitle?: Snippet;
    /** The body under the heading. */
    children?: Snippet;
    /** The buttons. */
    footer: Snippet;
    onCancel: () => void;
    /** While busy, Escape does nothing. */
    busy?: boolean;
    /** `alertdialog` for a question that needs an answer. */
    role?: "dialog" | "alertdialog";
    size?: "sm" | "md";
    /** The id of the element that describes the dialog. */
    describedBy?: string;
    testid?: string;
  } = $props();

  const titleId = $props.id();
  let dialog = $state<HTMLElement | null>(null);

  $effect(() => {
    dialog?.querySelector<HTMLElement>("[data-autofocus]")?.focus();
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
  <div class="animate-backdrop absolute inset-0 bg-backdrop backdrop-blur-[3px]" aria-hidden="true" data-testid="modal-backdrop"></div>
  <div
    bind:this={dialog}
    class="animate-pop relative flex max-h-full w-full flex-col rounded-3xl border border-border bg-surface shadow-pop"
    class:max-w-sm={size === "sm"}
    class:max-w-md={size === "md"}
    {role}
    aria-modal="true"
    aria-labelledby={titleId}
    aria-describedby={describedBy}
    data-testid={testid}
  >
    <div class="min-h-0 overflow-y-auto px-6 pt-5 pb-4">
      {#if icon}
        <div class="flex items-center gap-3">
          {@render icon()}
          <div class="min-w-0">
            <h2 id={titleId} class="text-base font-semibold tracking-tight text-fg">{@render title()}</h2>
            {@render subtitle?.()}
          </div>
        </div>
      {:else}
        <h2 id={titleId} class="text-base font-semibold tracking-tight text-fg">{@render title()}</h2>
        {@render subtitle?.()}
      {/if}
      {@render children?.()}
    </div>
    <div class="flex justify-end gap-2 rounded-b-3xl border-t border-border bg-surface-2/70 px-6 py-3.5">
      {@render footer()}
    </div>
  </div>
</div>
