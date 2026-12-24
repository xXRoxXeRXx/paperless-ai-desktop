<script lang="ts" generics="T extends string | number">
  import Check from "lucide-svelte/icons/check";
  import ChevronDown from "lucide-svelte/icons/chevron-down";
  import type { Snippet } from "svelte";

  // One choice out of a list that shows only the current one until it is opened. The focus stays on
  // the field (ARIA "select-only combobox"); a native <select> cannot show swatches in every web view.
  let {
    value,
    options,
    label,
    lang,
    onChange,
    leading,
    labelledBy,
    describedBy,
    testid,
    class: className = "",
  }: {
    value: T;
    options: readonly T[];
    /** The visible text of an option. */
    label: (option: T) => string;
    /** The language of that text, when it is not the UI language. */
    lang?: (option: T) => string | undefined;
    /** Called only when another option than the current one is chosen. */
    onChange: (option: T) => void;
    /** Shown left of the text of an option, for example a swatch. */
    leading?: Snippet<[T]>;
    /** The id of the element that labels the field. */
    labelledBy: string;
    /** The id of the element that describes the field. */
    describedBy?: string;
    testid?: string;
    class?: string;
  } = $props();

  const id = $props.id();
  /** Between the field and the list, and between the list and the edge of the visible area. */
  const GAP = 4;

  let open = $state(false);
  /** The option the arrow keys are on; it is chosen only with Enter, Space or a click. */
  let active = $state(0);
  let above = $state(false);
  let maxHeight = $state<number | null>(null);
  let field = $state<HTMLElement | null>(null);
  let list = $state<HTMLElement | null>(null);

  function show() {
    active = Math.max(0, options.indexOf(value));
    maxHeight = null;
    open = true;
    // WebKit does not reliably focus on a click, and losing the focus is what closes the list.
    field?.focus();
  }

  function choose(index: number) {
    open = false;
    const option = options[index];
    if (option !== undefined && option !== value) onChange(option);
  }

  /** The part of the window the list may cover: what the scrolling area around the field shows. */
  function visibleArea(element: HTMLElement): { top: number; bottom: number } {
    let top = 0;
    let bottom = window.innerHeight;
    for (let parent = element.parentElement; parent; parent = parent.parentElement) {
      if (!/auto|scroll|hidden|clip/.test(getComputedStyle(parent).overflowY)) continue;
      const rect = parent.getBoundingClientRect();
      top = Math.max(top, rect.top);
      bottom = Math.min(bottom, rect.bottom);
    }
    return { top, bottom };
  }

  // Opens downwards, or upwards when only there is more room, and scrolls when neither is enough.
  $effect(() => {
    if (!list || !field) return;
    field.scrollIntoView({ block: "nearest" });
    const area = visibleArea(field);
    const rect = field.getBoundingClientRect();
    const below = area.bottom - rect.bottom - 2 * GAP;
    const over = rect.top - area.top - 2 * GAP;
    const height = list.scrollHeight + list.offsetHeight - list.clientHeight;
    above = height > below && over > below;
    maxHeight = Math.max(0, above ? over : below);
  });

  $effect(() => {
    // Again once the height is known.
    void maxHeight;
    list?.children[active]?.scrollIntoView({ block: "nearest" });
  });

  /** The next option that starts with the typed character, from the active one on. */
  function find(character: string): number {
    for (let step = 1; step <= options.length; step++) {
      const index = (active + step) % options.length;
      if (label(options[index]).toLocaleLowerCase().startsWith(character.toLocaleLowerCase())) return index;
    }
    return active;
  }

  function keydown(event: KeyboardEvent) {
    if (event.ctrlKey || event.metaKey) return;
    const { key } = event;
    if (!open) {
      if (!["Enter", " ", "ArrowDown", "ArrowUp"].includes(key)) return;
      event.preventDefault();
      if (!event.repeat) show();
      return;
    }
    if (key === "Enter" || key === " ") {
      if (!event.repeat) choose(active);
    } else if (key === "Escape") open = false;
    else if (key === "ArrowDown") active = Math.min(active + 1, options.length - 1);
    else if (key === "ArrowUp") active = Math.max(active - 1, 0);
    else if (key === "Home") active = 0;
    else if (key === "End") active = options.length - 1;
    else if (key.length === 1) active = find(key);
    else return;
    // Also tells a Modal around it that this Escape is answered.
    event.preventDefault();
  }
</script>

<svelte:window onresize={() => (open = false)} />

{#snippet content(option: T)}
  {@render leading?.(option)}
  <span class="min-w-0 flex-1 truncate" lang={lang?.(option)}>{label(option)}</span>
{/snippet}

<div class="relative {className}">
  <!-- Not a <button>: on macOS, Tab passes over buttons unless the system is set to reach them. -->
  <div
    bind:this={field}
    class="flex h-9 cursor-pointer items-center gap-2 rounded-[10px] border border-border bg-surface px-2.5 text-[0.83rem] font-medium text-fg shadow-xs transition-colors select-none hover:border-border-strong"
    role="combobox"
    tabindex="0"
    aria-haspopup="listbox"
    aria-expanded={open}
    aria-controls="{id}-list"
    aria-activedescendant={open ? `${id}-${active}` : undefined}
    aria-labelledby={labelledBy}
    aria-describedby={describedBy}
    onclick={() => (open ? (open = false) : show())}
    onkeydown={keydown}
    onblur={() => (open = false)}
    data-testid={testid}
  >
    {@render content(value)}
    <ChevronDown class="size-4 shrink-0 text-muted" aria-hidden="true" />
  </div>

  {#if open}
    <div
      bind:this={list}
      id="{id}-list"
      class="absolute inset-x-0 z-10 overflow-y-auto rounded-[10px] border border-border-strong bg-surface p-1 shadow-pop {above
        ? 'bottom-full mb-1'
        : 'top-full mt-1'}"
      style:max-height={maxHeight === null ? undefined : `${maxHeight}px`}
      role="listbox"
      tabindex="-1"
      aria-labelledby={labelledBy}
      onmousedown={(event) => event.preventDefault()}
    >
      {#each options as option, index (option)}
        <!-- The keys are handled by the field, which keeps the focus. -->
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <div
          id="{id}-{index}"
          class="flex min-h-8 cursor-pointer items-center gap-2 rounded-md px-1.5 text-[0.83rem] font-medium text-fg select-none"
          class:bg-surface-3={index === active}
          role="option"
          tabindex="-1"
          aria-selected={option === value}
          onclick={() => choose(index)}
          onpointermove={() => (active = index)}
        >
          {@render content(option)}
          {#if option === value}
            <Check class="size-4 shrink-0 text-accent-text" aria-hidden="true" />
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</div>
