<script lang="ts" module>
  /** The open dialogs; the last one lies on top. */
  const open: HTMLDialogElement[] = [];
</script>

<script lang="ts">
  import type { Snippet } from "svelte";

  // A dialog over the whole window, in the look of the web UI's Modal. Escape cancels unless
  // `busy`; the element marked `data-autofocus` (the safe answer) gets the focus when it opens.
  // As a native modal dialog it lies over everything opened before it, and neither Tab nor a click
  // reaches the page behind it.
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
  let dialog = $state<HTMLDialogElement | null>(null);

  $effect(() => {
    const element = dialog;
    if (!element) return;
    element.showModal();
    element.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    open.push(element);
    return () => void open.splice(open.indexOf(element), 1);
  });

  function keydown(event: KeyboardEvent) {
    // Only the dialog on top answers. Once it did, it may be closed before the next one hears of it.
    if (event.key !== "Escape" || event.defaultPrevented || open.at(-1) !== dialog) return;
    // Also while busy: the browser would close the dialog by itself.
    event.preventDefault();
    if (!busy) onCancel();
  }
</script>

<svelte:window onkeydown={keydown} />

<dialog
  bind:this={dialog}
  class="fixed inset-0 flex size-full max-h-none max-w-none items-center justify-center bg-transparent p-6 text-fg backdrop:bg-transparent"
  {role}
  aria-modal="true"
  aria-labelledby={titleId}
  aria-describedby={describedBy}
  data-testid={testid}
  oncancel={(event) => event.preventDefault()}
>
  <div class="animate-backdrop absolute inset-0 bg-backdrop backdrop-blur-[3px]" aria-hidden="true" data-testid="modal-backdrop"></div>
  <div
    class="animate-pop relative flex max-h-full w-full flex-col rounded-3xl border border-border bg-surface shadow-pop"
    class:max-w-sm={size === "sm"}
    class:max-w-md={size === "md"}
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
</dialog>
