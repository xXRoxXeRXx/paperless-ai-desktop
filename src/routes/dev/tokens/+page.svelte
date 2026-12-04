<script lang="ts">
  import { accents, applyAppearance, themes, tokenGroups, type Accent, type Theme } from "./tokens";

  let theme = $state<Theme>("light");
  let accent = $state<Accent>("iris");

  $effect(() => {
    applyAppearance(document.documentElement, theme, accent);
  });
</script>

<!-- Developer tool: shows token identifiers and type specimens only, so it has no translated copy. -->
<main class="min-h-screen bg-canvas p-8 text-fg">
  <div class="mb-8 flex flex-wrap items-center gap-6 font-mono text-xs">
    <div class="flex gap-1" role="group" aria-label="data-theme">
      {#each themes as value (value)}
        <button
          class="rounded-md border px-2.5 py-1 {theme === value
            ? 'border-accent bg-accent text-on-accent'
            : 'border-border bg-surface text-muted'}"
          onclick={() => (theme = value)}>{value}</button
        >
      {/each}
    </div>
    <div class="flex gap-1" role="group" aria-label="data-accent">
      {#each accents as value (value)}
        <button
          class="rounded-md border px-2.5 py-1 {accent === value
            ? 'border-accent bg-accent text-on-accent'
            : 'border-border bg-surface text-muted'}"
          onclick={() => (accent = value)}>{value}</button
        >
      {/each}
    </div>
  </div>

  {#each Object.entries(tokenGroups) as [group, names] (group)}
    <section class="mb-8">
      <h2 class="mb-3 font-mono text-xs tracking-wide text-muted uppercase">{group}</h2>
      <div class="grid grid-cols-[repeat(auto-fill,minmax(9rem,1fr))] gap-3">
        {#each names as name (name)}
          <div class="overflow-hidden rounded-xl border border-border bg-surface shadow-card" data-token={name}>
            {#if group === "shadows"}
              <div class="flex h-16 items-center justify-center bg-surface-2">
                <div class="size-10 rounded-lg bg-surface" style="box-shadow: var(--{name})"></div>
              </div>
            {:else if group === "text"}
              <div class="flex h-16 items-center justify-center bg-surface text-2xl font-semibold" style="color: var(--{name})">
                Aa
              </div>
            {:else}
              <div class="h-16 border-b border-border" style="background: var(--{name})"></div>
            {/if}
            <div class="px-3 py-2 font-mono text-[11px] text-muted">--{name}</div>
          </div>
        {/each}
      </div>
    </section>
  {/each}

  <section class="mb-8">
    <h2 class="mb-3 font-mono text-xs tracking-wide text-muted uppercase">fonts</h2>
    <p class="font-sans text-lg">Geist Variable · 0123456789 · ÄÖÜ äöü ß</p>
    <p class="font-mono text-sm text-muted">Geist Mono Variable · 0123456789</p>
  </section>
</main>
