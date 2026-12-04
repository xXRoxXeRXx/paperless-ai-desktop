<script lang="ts">
  import ArrowLeft from "lucide-svelte/icons/arrow-left";
  import Check from "lucide-svelte/icons/check";
  import CircleX from "lucide-svelte/icons/circle-x";
  import Monitor from "lucide-svelte/icons/monitor";
  import Moon from "lucide-svelte/icons/moon";
  import Sun from "lucide-svelte/icons/sun";
  import { _ } from "svelte-i18n";
  import type { AccentSetting, LanguageSetting, ThemeSetting } from "../tauri/desktop-adapter";
  import { ACCENT_OPTIONS, LANGUAGE_OPTIONS, MAX_PARALLELISM, MIN_PARALLELISM, THEME_OPTIONS } from "./preferences";
  import type { SettingsController } from "./settings-controller.svelte";

  let { controller, onBack }: { controller: SettingsController; onBack?: () => void } = $props();

  const THEME_ICONS = { system: Monitor, light: Sun, dark: Moon } as const;
  const parallelismOptions = Array.from(
    { length: MAX_PARALLELISM - MIN_PARALLELISM + 1 },
    (_, index) => MIN_PARALLELISM + index,
  );

  const segment =
    "relative flex min-h-9 cursor-pointer items-center justify-center gap-1.5 rounded-lg px-3 text-[0.83rem] font-medium text-muted transition-colors hover:text-fg has-[:checked]:bg-surface has-[:checked]:text-fg has-[:checked]:shadow-xs dark:has-[:checked]:bg-surface-3 has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-accent";
  const group = "grid gap-1 rounded-xl border border-border bg-surface-2 p-1";
</script>

<main class="min-h-screen bg-canvas px-6 py-8" data-testid="settings">
  <div class="mx-auto w-full max-w-[720px]">
    <button class="btn btn-ghost -ml-3" type="button" onclick={() => onBack?.()}>
      <ArrowLeft class="size-4" aria-hidden="true" />
      {$_("settings_back")}
    </button>
    <h1 class="mt-2 text-[26px] font-semibold tracking-tight text-fg">{$_("settings_title")}</h1>

    {#if controller.saveFailed}
      <div class="alert alert-danger mt-4" role="alert" data-testid="settings-save-failed">
        <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        <div class="min-w-0 flex-1 font-medium text-fg">{$_("settings_save_failed")}</div>
      </div>
    {/if}

    <section class="mt-6" aria-labelledby="settings-appearance">
      <h2 id="settings-appearance" class="text-[15px] font-semibold tracking-tight text-fg">
        {$_("settings_appearance")}
      </h2>
      <div class="mt-3 divide-y divide-border rounded-xl border border-border bg-sheet shadow-card">
        <fieldset class="p-4">
          <legend class="label float-left mb-2 w-full">{$_("settings_language")}</legend>
          <div class="{group} clear-both grid-cols-3" data-testid="settings-language">
            {#each LANGUAGE_OPTIONS as value (value)}
              <label class={segment}>
                <input
                  class="sr-only"
                  type="radio"
                  name="language"
                  {value}
                  checked={controller.preferences.language === value}
                  onchange={() => controller.update({ language: value as LanguageSetting })}
                />
                {$_(`settings_language_${value}`)}
              </label>
            {/each}
          </div>
          <p class="hint mt-2">{$_("settings_language_hint")}</p>
        </fieldset>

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

        <fieldset class="p-4">
          <legend class="label float-left mb-2 w-full">{$_("settings_accent")}</legend>
          <div class="clear-both flex flex-wrap gap-2" data-testid="settings-accent">
            {#each ACCENT_OPTIONS as value (value)}
              <label
                class="flex cursor-pointer items-center gap-2 rounded-lg border border-border bg-surface py-1.5 pr-3 pl-1.5 text-[0.83rem] font-medium text-muted transition-colors hover:text-fg has-[:checked]:border-accent has-[:checked]:text-fg has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-accent"
                data-accent={value}
              >
                <input
                  class="sr-only"
                  type="radio"
                  name="accent"
                  {value}
                  checked={controller.preferences.accent === value}
                  onchange={() => controller.update({ accent: value as AccentSetting })}
                />
                <span class="grid size-6 place-items-center rounded-md bg-accent text-on-accent" aria-hidden="true">
                  {#if controller.preferences.accent === value}
                    <Check class="size-3.5" />
                  {/if}
                </span>
                {$_(`settings_accent_${value}`)}
              </label>
            {/each}
          </div>
        </fieldset>
      </div>
    </section>

    <section class="mt-8" aria-labelledby="settings-sync">
      <h2 id="settings-sync" class="text-[15px] font-semibold tracking-tight text-fg">{$_("settings_sync")}</h2>
      <div class="mt-3 rounded-xl border border-border bg-sheet shadow-card">
        <fieldset class="p-4">
          <legend class="label float-left mb-2 w-full">{$_("settings_parallelism")}</legend>
          <div class="{group} clear-both grid-cols-8" data-testid="settings-parallelism">
            {#each parallelismOptions as value (value)}
              <label class="{segment} px-0 tabular-nums">
                <input
                  class="sr-only"
                  type="radio"
                  name="parallelism"
                  {value}
                  checked={controller.preferences.uploadParallelism === value}
                  onchange={() => controller.update({ uploadParallelism: value })}
                />
                {value}
              </label>
            {/each}
          </div>
          <p class="hint mt-2">{$_("settings_parallelism_hint")}</p>
        </fieldset>
      </div>
    </section>
  </div>
</main>
