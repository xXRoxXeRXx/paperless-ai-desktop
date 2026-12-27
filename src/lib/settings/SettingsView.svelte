<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import Monitor from "lucide-svelte/icons/monitor";
  import Moon from "lucide-svelte/icons/moon";
  import Sun from "lucide-svelte/icons/sun";
  import { _ } from "svelte-i18n";
  import { localeNames } from "../i18n/index";
  import type { ThemeSetting } from "../tauri/desktop-adapter";
  import Dropdown from "../ui/Dropdown.svelte";
  import type { UpdateController } from "../update/update-controller.svelte";
  import SwitchRow from "./SwitchRow.svelte";
  import { ACCENT_OPTIONS, LANGUAGE_OPTIONS, PARALLELISM_OPTIONS, THEME_OPTIONS } from "./preferences";
  import type { SettingsController } from "./settings-controller.svelte";

  let { controller, updates }: { controller: SettingsController; updates: UpdateController } = $props();

  const THEME_ICONS = { system: Monitor, light: Sun, dark: Moon } as const;

  const segment =
    "relative flex min-h-9 cursor-pointer items-center justify-center gap-1.5 rounded-lg px-3 text-[0.83rem] font-medium text-muted transition-colors hover:text-fg has-[:checked]:bg-surface has-[:checked]:text-fg has-[:checked]:shadow-xs dark:has-[:checked]:bg-surface-3 has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-accent";
  const group = "grid gap-1 rounded-xl border border-border bg-surface-2 p-1";
</script>

<!-- Settings: how the app looks, how it synchronizes and how it updates. -->
<div data-testid="settings">
  {#if controller.saveFailed}
    <div class="alert alert-danger mb-6" role="alert" data-testid="settings-save-failed">
      <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="min-w-0 flex-1 font-medium text-fg">{$_("settings_save_failed")}</div>
    </div>
  {/if}

  <section aria-labelledby="settings-appearance">
    <h2 id="settings-appearance" class="text-[15px] font-semibold tracking-tight text-fg">
      {$_("settings_appearance")}
    </h2>
    <div class="mt-3 divide-y divide-border rounded-xl border border-border bg-sheet">
      <div class="flex items-center gap-4 p-4">
        <div class="min-w-0 flex-1">
          <span class="label mb-0" id="settings-language-title">{$_("settings_language")}</span>
          <p class="hint mt-1" id="settings-language-hint">{$_("settings_language_hint")}</p>
        </div>
        <Dropdown
          class="w-48 shrink-0"
          value={controller.preferences.language}
          options={LANGUAGE_OPTIONS}
          label={(language) => (language === "system" ? $_("settings_language_system") : localeNames[language])}
          lang={(language) => (language === "system" ? undefined : language)}
          onChange={(language) => controller.update({ language })}
          labelledBy="settings-language-title"
          describedBy="settings-language-hint"
          testid="settings-language"
        />
      </div>

      <fieldset class="p-4">
        <legend class="label float-left mb-2 w-full">{$_("settings_theme")}</legend>
        <div class="{group} clear-both grid-cols-3" data-testid="settings-theme">
          {#each THEME_OPTIONS as value (value)}
            {@const Icon = THEME_ICONS[value]}
            <label class={segment}>
              <input
                class="sr-only"
                type="radio"
                name="theme"
                {value}
                checked={controller.preferences.theme === value}
                onchange={() => controller.update({ theme: value as ThemeSetting })}
              />
              <Icon class="size-4" aria-hidden="true" />
              {$_(`settings_theme_${value}`)}
            </label>
          {/each}
        </div>
      </fieldset>

      <div class="flex items-center gap-4 p-4">
        <span class="label mb-0 min-w-0 flex-1" id="settings-accent-title">{$_("settings_accent")}</span>
        <Dropdown
          class="w-48 shrink-0"
          value={controller.preferences.accent}
          options={ACCENT_OPTIONS}
          label={(accent) => $_(`settings_accent_${accent}`)}
          onChange={(accent) => controller.update({ accent })}
          labelledBy="settings-accent-title"
          testid="settings-accent"
        >
          {#snippet leading(accent)}
            <span class="size-4 shrink-0 rounded-[5px] bg-accent" data-accent={accent} aria-hidden="true"></span>
          {/snippet}
        </Dropdown>
      </div>
    </div>
  </section>

  <section class="mt-8" aria-labelledby="settings-sync">
    <h2 id="settings-sync" class="text-[15px] font-semibold tracking-tight text-fg">{$_("settings_sync")}</h2>
    <div class="mt-3 rounded-xl border border-border bg-sheet">
      <div class="flex items-start gap-4 p-4">
        <div class="min-w-0 flex-1">
          <span class="label" id="settings-parallelism-title">{$_("settings_parallelism")}</span>
          <p class="hint mt-1" id="settings-parallelism-hint">{$_("settings_parallelism_hint")}</p>
        </div>
        <Dropdown
          class="w-48 shrink-0 tabular-nums"
          value={controller.preferences.uploadParallelism}
          options={PARALLELISM_OPTIONS}
          label={String}
          onChange={(uploadParallelism) => controller.update({ uploadParallelism })}
          labelledBy="settings-parallelism-title"
          describedBy="settings-parallelism-hint"
          testid="settings-parallelism"
        />
      </div>
      <SwitchRow
        class="border-t border-border"
        id="settings-start-with-system"
        title={$_("settings_start_with_system")}
        hint={$_("settings_start_with_system_hint")}
        checked={controller.preferences.startWithSystem}
        onChange={(checked) => controller.update({ startWithSystem: checked })}
      />
    </div>
  </section>

  {#if updates.supported}
    <section class="mt-8" aria-labelledby="settings-updates" data-testid="settings-updates">
      <h2 id="settings-updates" class="text-[15px] font-semibold tracking-tight text-fg">{$_("settings_updates")}</h2>
      <div class="mt-3 rounded-xl border border-border bg-sheet">
        <div class="flex flex-wrap items-center gap-x-3 gap-y-1.5 px-4 py-3">
          <span class="min-w-0 flex-1 text-[0.88rem] text-muted" aria-live="polite" data-testid="settings-updates-status">
            {#if updates.lastCheck === "available" && updates.available}
              <span class="font-medium text-fg">
                {$_("settings_updates_available", { values: { version: updates.available.version } })}
              </span>
            {:else if updates.lastCheck === "current"}
              {$_("settings_updates_current")}
            {:else if updates.lastCheck === "failed"}
              {$_("settings_updates_failed")}
            {:else}
              {$_("settings_updates_none")}
            {/if}
          </span>
          {#if updates.lastCheck === "available" && updates.available}
            <button class="btn btn-primary" type="button" onclick={() => updates.show()}>
              {$_("settings_updates_show")}
            </button>
          {:else}
            <button
              class="btn btn-secondary"
              type="button"
              disabled={updates.checking}
              onclick={() => updates.check()}
              data-testid="settings-updates-check"
            >
              {#if updates.checking}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
              {$_("settings_updates_check")}
            </button>
          {/if}
        </div>
        <SwitchRow
          class="border-t border-border"
          id="settings-check-for-updates"
          title={$_("settings_updates_auto")}
          hint={$_("settings_updates_auto_hint")}
          checked={controller.preferences.checkForUpdates}
          onChange={(checked) => controller.update({ checkForUpdates: checked })}
        />
      </div>
    </section>
  {/if}
</div>
