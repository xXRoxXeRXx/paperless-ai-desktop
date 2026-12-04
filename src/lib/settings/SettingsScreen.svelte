<script lang="ts">
  import ArrowLeft from "lucide-svelte/icons/arrow-left";
  import Check from "lucide-svelte/icons/check";
  import ChevronDown from "lucide-svelte/icons/chevron-down";
  import CircleX from "lucide-svelte/icons/circle-x";
  import ExternalLink from "lucide-svelte/icons/external-link";
  import FolderOpen from "lucide-svelte/icons/folder-open";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import LogOut from "lucide-svelte/icons/log-out";
  import Monitor from "lucide-svelte/icons/monitor";
  import Moon from "lucide-svelte/icons/moon";
  import Sun from "lucide-svelte/icons/sun";
  import { onMount } from "svelte";
  import { _ } from "svelte-i18n";
  import type { Account, AccentSetting, LanguageSetting, ThemeSetting } from "../tauri/desktop-adapter";
  import { type AboutController, displayUrl, REPOSITORY_URL } from "./about-controller.svelte";
  import type { UpdateController } from "../update/update-controller.svelte";
  import LicenseList from "./LicenseList.svelte";
  import SwitchRow from "./SwitchRow.svelte";
  import { ACCENT_OPTIONS, LANGUAGE_OPTIONS, MAX_PARALLELISM, MIN_PARALLELISM, THEME_OPTIONS } from "./preferences";
  import type { SettingsController } from "./settings-controller.svelte";

  let {
    controller,
    about,
    updates,
    account,
    signingOut = false,
    onSignOut,
    onBack,
  }: {
    controller: SettingsController;
    about: AboutController;
    updates: UpdateController;
    account: Account;
    signingOut?: boolean;
    onSignOut?: () => void;
    onBack?: () => void;
  } = $props();

  // Versions and archive mode are read each time the page opens.
  onMount(() => void about.load());

  const archiveMode = $derived(about.instance?.archiveMode ?? null);

  const THEME_ICONS = { system: Monitor, light: Sun, dark: Moon } as const;
  const parallelismOptions = Array.from(
    { length: MAX_PARALLELISM - MIN_PARALLELISM + 1 },
    (_, index) => MIN_PARALLELISM + index,
  );

  const segment =
    "relative flex min-h-9 cursor-pointer items-center justify-center gap-1.5 rounded-lg px-3 text-[0.83rem] font-medium text-muted transition-colors hover:text-fg has-[:checked]:bg-surface has-[:checked]:text-fg has-[:checked]:shadow-xs dark:has-[:checked]:bg-surface-3 has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-accent";
  const group = "grid gap-1 rounded-xl border border-border bg-surface-2 p-1";
  const row = "grid gap-1 px-4 py-3 sm:grid-cols-[180px_1fr] sm:items-center sm:gap-4";
  const term = "text-[0.83rem] text-muted";
  const value = "min-w-0 text-[0.88rem] text-fg";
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

    <section class="mt-6" aria-labelledby="settings-account" data-testid="settings-account">
      <h2 id="settings-account" class="text-[15px] font-semibold tracking-tight text-fg">{$_("settings_account")}</h2>
      <div class="mt-3 rounded-xl border border-border bg-sheet shadow-card">
        <dl class="divide-y divide-border">
          <div class={row}>
            <dt class={term}>{$_("settings_account_user")}</dt>
            <dd class="{value} flex items-center gap-2.5">
              <span
                class="grid size-7 shrink-0 place-items-center rounded-full bg-accent-soft text-[0.8rem] font-semibold text-accent-text"
                aria-hidden="true"
              >
                {account.displayName.trim().charAt(0).toUpperCase()}
              </span>
              <span class="truncate font-medium" data-testid="settings-account-user">{account.displayName}</span>
            </dd>
          </div>
          <div class={row}>
            <dt class={term}>{$_("settings_account_instance")}</dt>
            <dd class="{value} truncate font-mono text-[0.83rem]" data-testid="settings-account-instance">
              {account.instanceUrl}
            </dd>
          </div>
          <div class={row}>
            <dt class={term}>{$_("settings_account_mode")}</dt>
            <dd class={value} data-testid="settings-account-mode">
              {#if !about.loaded}
                <span class="text-faint">…</span>
              {:else if archiveMode}
                <span class="rounded-full border border-border bg-surface-2 px-2 py-0.5 text-[0.75rem] font-medium text-muted">
                  {archiveMode === "builtin" ? $_("main_mode_builtin") : $_("main_mode_companion")}
                </span>
              {:else}
                <span class="text-muted">{$_("settings_account_mode_unknown")}</span>
              {/if}
            </dd>
          </div>
        </dl>
        <div class="flex flex-wrap items-center gap-3 rounded-b-xl border-t border-border bg-surface-2/70 px-4 py-3">
          <p class="hint min-w-0 flex-1 basis-64">{$_("settings_sign_out_hint")}</p>
          <button
            class="btn btn-secondary"
            type="button"
            disabled={signingOut}
            onclick={() => onSignOut?.()}
            data-testid="settings-sign-out"
          >
            {#if signingOut}
              <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
            {:else}
              <LogOut class="size-4" aria-hidden="true" />
            {/if}
            {$_("main_sign_out")}
          </button>
        </div>
      </div>
    </section>

    <section class="mt-8" aria-labelledby="settings-appearance">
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

    <section class="mt-8" aria-labelledby="settings-about" data-testid="settings-about">
      <h2 id="settings-about" class="text-[15px] font-semibold tracking-tight text-fg">{$_("settings_about")}</h2>
      {#if about.openFailed}
        <div class="alert alert-danger mt-3" role="alert" data-testid="settings-open-failed">
          <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          <div class="min-w-0 flex-1 font-medium text-fg">{$_("settings_about_open_failed")}</div>
        </div>
      {/if}
      {#if about.logFolderFailed}
        <div class="alert alert-danger mt-3" role="alert" data-testid="settings-log-folder-failed">
          <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          <div class="min-w-0 flex-1 font-medium text-fg">{$_("settings_about_log_folder_failed")}</div>
        </div>
      {/if}
      <div class="mt-3 rounded-xl border border-border bg-sheet shadow-card">
        <dl class="divide-y divide-border">
          <div class={row}>
            <dt class={term}>{$_("settings_about_app_version")}</dt>
            <dd class="{value} font-mono tabular-nums" data-testid="settings-app-version">
              {about.loaded ? (about.appVersion ?? $_("settings_about_unknown")) : "…"}
            </dd>
          </div>
          <div class={row}>
            <dt class={term}>{$_("settings_about_instance_version")}</dt>
            <dd class="{value} font-mono tabular-nums" data-testid="settings-instance-version">
              {about.loaded ? (about.instance?.version ?? $_("settings_about_unknown")) : "…"}
            </dd>
          </div>
          <div class={row}>
            <dt class={term}>{$_("settings_about_repository")}</dt>
            <dd class={value}>
              <button
                class="link-button inline-flex max-w-full items-center gap-1.5 text-left"
                type="button"
                onclick={() => about.openRepository()}
                data-testid="settings-repository"
              >
                <span class="truncate">{displayUrl(REPOSITORY_URL)}</span>
                <ExternalLink class="size-3.5 shrink-0" aria-hidden="true" />
              </button>
            </dd>
          </div>
          <div class={row}>
            <dt class={term}>{$_("settings_about_log")}</dt>
            <dd class={value}>
              <button
                class="link-button inline-flex max-w-full items-center gap-1.5 text-left"
                type="button"
                onclick={() => about.openLogFolder()}
                data-testid="settings-log-folder"
              >
                <span class="truncate">{$_("settings_about_log_open")}</span>
                <FolderOpen class="size-3.5 shrink-0" aria-hidden="true" />
              </button>
            </dd>
          </div>
          <div class={row}>
            <dt class={term}>{$_("settings_updates")}</dt>
            <dd class="{value} flex flex-wrap items-center gap-x-3 gap-y-1.5">
              <span class="min-w-0 flex-1 text-muted" aria-live="polite" data-testid="settings-updates-status">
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
            </dd>
          </div>
          <div class={row}>
            <dt class={term}>{$_("settings_about_license")}</dt>
            <dd class={value}>{$_("settings_about_license_value")}</dd>
          </div>
        </dl>
        <SwitchRow
          class="border-t border-border"
          id="settings-check-for-updates"
          title={$_("settings_updates_auto")}
          hint={$_("settings_updates_auto_hint")}
          checked={controller.preferences.checkForUpdates}
          onChange={(checked) => controller.update({ checkForUpdates: checked })}
        />
        <div class="border-t border-border">
          <button
            class="flex w-full items-center gap-3 px-4 py-3 text-left transition-colors hover:bg-surface-2/70 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent"
            type="button"
            aria-expanded={about.licensesOpen}
            aria-controls="settings-licenses"
            onclick={() => about.toggleLicenses()}
            data-testid="settings-licenses-toggle"
          >
            <span class="min-w-0 flex-1">
              <span class="block text-[0.88rem] font-medium text-fg">{$_("settings_licenses")}</span>
              <span class="hint block">{$_("settings_licenses_hint")}</span>
            </span>
            <span class="text-[0.83rem] font-medium text-muted">
              {about.licensesOpen ? $_("settings_licenses_hide") : $_("settings_licenses_show")}
            </span>
            <ChevronDown
              class="size-4 text-muted transition-transform {about.licensesOpen ? 'rotate-180' : ''}"
              aria-hidden="true"
            />
          </button>
          {#if about.licensesOpen}
            <div id="settings-licenses" class="border-t border-border px-4 pt-3 pb-4" data-testid="settings-licenses">
              <LicenseList controller={about} />
            </div>
          {/if}
        </div>
      </div>
    </section>
  </div>
</main>
