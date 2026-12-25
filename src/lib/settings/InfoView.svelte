<script lang="ts">
  import ChevronDown from "lucide-svelte/icons/chevron-down";
  import CircleX from "lucide-svelte/icons/circle-x";
  import ExternalLink from "lucide-svelte/icons/external-link";
  import FolderOpen from "lucide-svelte/icons/folder-open";
  import { onMount } from "svelte";
  import { _ } from "svelte-i18n";
  import logo from "../assets/logo.png";
  import { type AboutController, displayUrl, ISSUES_URL, REPOSITORY_URL } from "./about-controller.svelte";
  import LicenseList from "./LicenseList.svelte";
  import type { LogsController } from "./logs-controller.svelte";

  let { about, logs }: { about: AboutController; logs: LogsController } = $props();

  // The version is read each time the page opens.
  onMount(() => void about.load());

  const row = "grid gap-1 px-4 py-3 sm:grid-cols-[180px_1fr] sm:items-center sm:gap-4";
  const term = "text-[0.83rem] text-muted";
  const value = "min-w-0 text-[0.88rem] text-fg";
</script>

<!-- Info: what this app is, its version, source and licences, and its log files on disk. -->
<div data-testid="settings-about">
  <div class="flex items-center gap-4">
    <img src={logo} alt="" class="size-14 shrink-0 object-contain" />
    <div class="min-w-0">
      <h2 class="text-[17px] font-semibold tracking-tight text-fg">{$_("app_name")}</h2>
      <p class="mt-0.5 text-[0.85rem] text-muted">{$_("home_tagline")}</p>
    </div>
  </div>

  {#if about.openFailed}
    <div class="alert alert-danger mt-6" role="alert" data-testid="settings-open-failed">
      <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="min-w-0 flex-1 font-medium text-fg">{$_("settings_about_open_failed")}</div>
    </div>
  {/if}

  <div class="mt-6 rounded-xl border border-border bg-sheet">
    <dl class="divide-y divide-border">
      <div class={row}>
        <dt class={term}>{$_("settings_about_app_version")}</dt>
        <dd class="{value} tabular-nums" data-testid="settings-app-version">
          {about.loaded ? (about.appVersion ?? $_("settings_about_unknown")) : "…"}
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
        <dt class={term}>{$_("settings_about_report_issue")}</dt>
        <dd class={value}>
          <button
            class="link-button inline-flex max-w-full items-center gap-1.5 text-left"
            type="button"
            onclick={() => about.openIssues()}
            data-testid="settings-issues"
          >
            <span class="truncate">{displayUrl(ISSUES_URL)}</span>
            <ExternalLink class="size-3.5 shrink-0" aria-hidden="true" />
          </button>
        </dd>
      </div>
      <div class={row}>
        <dt class={term}>{$_("settings_about_license")}</dt>
        <dd class={value}>{$_("settings_about_license_value")}</dd>
      </div>
    </dl>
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

  <section class="mt-6 rounded-xl border border-border bg-sheet" aria-labelledby="logs-files" data-testid="logs-files">
    <div class="flex flex-wrap items-center gap-3 px-4 py-3">
      <div class="min-w-0 flex-1 basis-64">
        <h2 id="logs-files" class="text-[0.88rem] font-medium text-fg">{$_("logs_files")}</h2>
        <p class="hint mt-0.5">{$_("logs_files_hint")}</p>
      </div>
      <button class="btn btn-secondary" type="button" onclick={() => logs.openFolder()} data-testid="logs-open-folder">
        <FolderOpen class="size-4" aria-hidden="true" />
        {$_("logs_files_open")}
      </button>
    </div>
  </section>
  {#if logs.folderFailed}
    <div class="alert alert-danger mt-3" role="alert" data-testid="logs-folder-failed">
      <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="min-w-0 flex-1 font-medium text-fg">{$_("logs_files_failed")}</div>
    </div>
  {/if}
</div>
