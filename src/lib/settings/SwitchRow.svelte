<script lang="ts">
  // One on/off setting: title and hint on the left, a switch on the right. The whole row toggles.
  let {
    id,
    title,
    hint,
    checked,
    onChange,
    class: className = "",
  }: {
    id: string;
    title: string;
    hint: string;
    checked: boolean;
    onChange: (checked: boolean) => void;
    class?: string;
  } = $props();
</script>

<label class="flex cursor-pointer items-start gap-4 p-4 {className}">
  <span class="min-w-0 flex-1">
    <span class="label block" id="{id}-title">{title}</span>
    <span class="hint mt-1 block" id="{id}-hint">{hint}</span>
  </span>
  <input
    class="peer sr-only"
    type="checkbox"
    role="switch"
    {checked}
    aria-labelledby="{id}-title"
    aria-describedby="{id}-hint"
    onchange={(event) => onChange(event.currentTarget.checked)}
    data-testid={id}
  />
  <span
    class="relative mt-0.5 h-6 w-10 shrink-0 rounded-full border border-border-strong bg-surface-3 transition-colors peer-checked:border-accent peer-checked:bg-accent peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-accent after:absolute after:top-0.5 after:left-0.5 after:size-[18px] after:rounded-full after:bg-surface after:shadow-xs dark:after:bg-fg after:transition-transform peer-checked:after:translate-x-4"
    aria-hidden="true"
  ></span>
</label>
