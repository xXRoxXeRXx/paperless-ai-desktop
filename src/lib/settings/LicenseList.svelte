<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import Search from "lucide-svelte/icons/search";
  import { _ } from "svelte-i18n";
  import type { AboutController } from "./about-controller.svelte";

  let { controller }: { controller: AboutController } = $props();

  const groups = $derived([
    { id: "rust", key: "settings_licenses_rust", components: controller.rustComponents },
    { id: "npm", key: "settings_licenses_npm", components: controller.npmComponents },
  ]);
</script>

{#if controller.licensesFailed}
  <div class="alert alert-danger" role="alert" data-testid="settings-licenses-failed">
    <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
    <div class="min-w-0 flex-1 font-medium text-fg">{$_("settings_licenses_failed")}</div>
  </div>
{:else if !controller.licenses}
  <div class="flex justify-center py-6 text-muted" aria-busy="true">
    <LoaderCircle class="size-5 animate-spin" aria-hidden="true" />
  </div>
{:else}
  <label class="relative block">
    <span class="sr-only">{$_("settings_licenses_filter")}</span>
    <Search class="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" aria-hidden="true" />
    <input
      class="input pl-9"
      type="search"
      placeholder={$_("settings_licenses_filter")}
      bind:value={controller.licenseQuery}
      data-testid="settings-licenses-filter"
    />
  </label>
  {#each groups as group (group.id)}
    <h3 class="mt-4 text-[0.8rem] font-semibold tracking-tight text-muted" data-testid="settings-licenses-{group.id}">
      {$_(group.key, { values: { count: group.components.length } })}
    </h3>
    {#if group.components.length === 0}
      <p class="hint mt-1.5">{$_("settings_licenses_none")}</p>
    {:else}
      <ul
        class="mt-1.5 max-h-72 divide-y divide-border overflow-y-auto rounded-lg border border-border bg-surface"
        aria-label={$_(group.key, { values: { count: group.components.length } })}
      >
        {#each group.components as component (`${component.name}@${component.version}`)}
          <li class="flex items-baseline gap-3 px-3 py-1.5 text-[0.8rem]">
            <span class="min-w-0 flex-1 truncate">
              <span class="font-medium text-fg">{component.name}</span>
              <span class="ml-1 font-mono text-[0.75rem] text-faint">{component.version}</span>
            </span>
            <span class="shrink-0 text-right font-mono text-[0.72rem] text-muted">{component.license}</span>
          </li>
        {/each}
      </ul>
    {/if}
  {/each}
{/if}
