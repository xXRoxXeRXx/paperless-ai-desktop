<script lang="ts">
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import LogIn from "lucide-svelte/icons/log-in";
  import Pause from "lucide-svelte/icons/pause";
  import Play from "lucide-svelte/icons/play";
  import Plus from "lucide-svelte/icons/plus";
  import { _, locale } from "svelte-i18n";
  import type { InstanceKind } from "../tauri/desktop-adapter";
  import {
    formatBytes,
    formatPercent,
    formatRate,
    instanceHost,
    type StatusView,
    type SyncStatusController,
  } from "./sync-status-controller.svelte";

  let {
    controller,
    instanceUrl,
    instanceKind,
    signedOut = false,
    onSignInAgain,
    onAddAccount,
  }: {
    controller: SyncStatusController;
    instanceUrl: string;
    instanceKind: InstanceKind;
    /** The Account has no credentials: nothing runs, whatever the backend reported last. */
    signedOut?: boolean;
    onSignInAgain?: () => void;
    onAddAccount?: () => void;
  } = $props();

  const view = $derived<StatusView>(signedOut ? { kind: "signInRequired" } : controller.view);
  const host = $derived(instanceHost(instanceUrl));
  /** A Paperless-AI Instance refused this device's API Key, a Paperless-ngx Instance the user's API Token. */
  const signInRequiredHint = $derived.by(() => {
    if (signedOut) return "status_signed_out_hint";
    return instanceKind === "paperlessNgx" ? "status_sign_in_required_hint_ngx" : "status_sign_in_required_hint";
  });

  /** Dot and text colour per state (tokens --success, --info, --warn, --danger). */
  const TONE: Record<string, { dot: string; text: string }> = {
    loading: { dot: "bg-faint", text: "text-muted" },
    synchronized: { dot: "bg-success", text: "text-success" },
    synchronizing: { dot: "bg-info live", text: "text-info" },
    paused: { dot: "bg-warn", text: "text-warn" },
    offline: { dot: "bg-warn", text: "text-warn" },
    httpRefused: { dot: "bg-warn", text: "text-warn" },
    proxyRefused: { dot: "bg-warn", text: "text-warn" },
    clientCertificateMissing: { dot: "bg-warn", text: "text-warn" },
    clientCertificateRefused: { dot: "bg-warn", text: "text-warn" },
    clientCertificateExpired: { dot: "bg-warn", text: "text-warn" },
    signInRequired: { dot: "bg-danger", text: "text-danger" },
    companionMode: { dot: "bg-warn", text: "text-warn" },
  };
  const tone = $derived(TONE[view.kind]);

  const CERTIFICATE_TITLES: Partial<Record<StatusView["kind"], string>> = {
    clientCertificateMissing: "status_certificate_missing",
    clientCertificateRefused: "status_certificate_refused",
    clientCertificateExpired: "status_certificate_expired",
  };
  /** Set while the server does not let this app's Client Certificate in. */
  const certificateTitle = $derived(CERTIFICATE_TITLES[view.kind]);
</script>

<section class="flex items-start gap-3" aria-live="polite" data-testid="sync-status" data-status={view.kind}>
  <span class="status-dot mt-[7px] shrink-0 {tone.dot}" aria-hidden="true"></span>
  <div class="min-w-0 flex-1">
    <p class="text-[15px] font-semibold {tone.text}" data-testid="sync-status-title">
      {#if view.kind === "loading"}
        {$_("status_loading")}
      {:else if view.kind === "synchronized"}
        {$_("status_synchronized")}
      {:else if view.kind === "synchronizing"}
        {#if view.done !== null && view.total !== null && view.total > 0}
          {$_("status_synchronizing_count", { values: { done: Math.min(view.done + 1, view.total), total: view.total } })}
        {:else}
          {$_("status_synchronizing")}
        {/if}
      {:else if view.kind === "paused"}
        {$_("status_paused")}
      {:else if view.kind === "offline"}
        {$_("status_offline")}
      {:else if view.kind === "httpRefused"}
        {$_("status_http_refused")}
      {:else if view.kind === "proxyRefused"}
        {$_("status_proxy_refused")}
      {:else if certificateTitle}
        {$_(certificateTitle)}
      {:else if view.kind === "companionMode"}
        {$_("status_companion_mode")}
      {:else}
        {$_("status_sign_in_required")}
      {/if}
    </p>

    {#if view.kind === "synchronizing"}
      {#if view.currentFile}
        <p class="mt-0.5 truncate text-[0.8rem] text-fg" title={view.currentFile} data-testid="sync-current-file">
          {view.currentFile}
        </p>
      {/if}
      {#if view.bytes}
        <!-- Not announced: it changes several times a second. -->
        <div class="mt-2 flex items-center gap-3" aria-live="off">
          <div
            class="h-2 min-w-0 flex-1 overflow-hidden rounded-full bg-surface-3"
            role="progressbar"
            aria-label={$_("status_synchronizing")}
            aria-valuemin="0"
            aria-valuemax="100"
            aria-valuenow={view.bytes.percent}
            data-testid="sync-progress"
          >
            <div
              class="h-full rounded-full bg-info transition-[width] duration-300 ease-out"
              style:width="{(view.bytes.done / view.bytes.total) * 100}%"
            ></div>
          </div>
          <span class="min-w-[2.75rem] shrink-0 text-right text-[0.8rem] font-semibold text-fg tabular-nums" data-testid="sync-percent">
            {formatPercent(view.bytes.percent, $locale ?? "en")}
          </span>
        </div>
      {/if}
      {#if view.remaining !== null}
        <p class="mt-1 text-[0.8rem] text-muted" aria-live="off" data-testid="sync-details">
          {#if view.bytes}
            <span class="tabular-nums" data-testid="sync-bytes">
              {$_("status_bytes", {
                values: {
                  done: formatBytes(view.bytes.done, $locale ?? "en"),
                  total: formatBytes(view.bytes.total, $locale ?? "en"),
                },
              })}
            </span>
            <span aria-hidden="true"> · </span>
          {/if}
          <span data-testid="sync-remaining">{$_("status_remaining", { values: { count: view.remaining } })}</span>
          {#if view.bytesPerSecond > 0}
            <span aria-hidden="true"> · </span>
            <span class="tabular-nums" data-testid="sync-rate">{formatRate(view.bytesPerSecond, $locale ?? "en")}</span>
          {/if}
        </p>
      {/if}
    {:else if view.kind === "synchronized"}
      <p class="mt-0.5 text-[0.8rem] text-muted">{$_("status_synchronized_hint")}</p>
    {:else if view.kind === "paused"}
      <p class="mt-0.5 text-[0.8rem] text-muted">{$_("status_paused_hint")}</p>
    {:else if view.kind === "offline"}
      <p class="mt-0.5 text-[0.8rem] text-muted" data-testid="sync-offline-hint">
        {$_("status_offline_hint", { values: { host } })}
      </p>
    {:else if view.kind === "httpRefused"}
      <p class="mt-0.5 text-[0.8rem] text-muted" data-testid="sync-http-refused-hint">
        {$_("status_http_refused_hint", { values: { host } })}
      </p>
    {:else if view.kind === "proxyRefused"}
      <p class="mt-0.5 text-[0.8rem] text-muted" data-testid="sync-proxy-refused-hint">
        {$_("status_proxy_refused_hint", { values: { host } })}
      </p>
    {:else if certificateTitle}
      <p class="mt-0.5 text-[0.8rem] text-muted" data-testid="sync-certificate-hint">
        {$_("status_certificate_hint", { values: { host } })}
      </p>
    {:else if view.kind === "signInRequired"}
      <p class="mt-0.5 text-[0.8rem] text-muted" data-testid="sync-sign-in-required-hint">
        {$_(signInRequiredHint, { values: { host } })}
      </p>
    {:else if view.kind === "companionMode"}
      <p class="mt-0.5 text-[0.8rem] text-muted" data-testid="sync-companion-mode">{$_("status_companion_mode_hint")}</p>
    {/if}

    {#if controller.toggleFailed}
      <p class="mt-1 text-[0.8rem] text-danger" role="alert">{$_("status_toggle_failed")}</p>
    {/if}
  </div>

  <!-- Signing in again also changes the Proxy Headers and the Client Certificate. -->
  {#if view.kind === "signInRequired" || view.kind === "proxyRefused" || certificateTitle}
    <button class="btn btn-primary shrink-0" type="button" onclick={() => onSignInAgain?.()}>
      <LogIn class="size-4" aria-hidden="true" />
      {$_("status_sign_in_again")}
    </button>
  {:else if view.kind === "companionMode"}
    <button
      class="btn btn-primary shrink-0"
      type="button"
      onclick={() => onAddAccount?.()}
      data-testid="sync-add-ngx"
    >
      <Plus class="size-4" aria-hidden="true" />
      {$_("status_companion_mode_add")}
    </button>
  {:else if view.kind !== "loading"}
    <button
      class="btn btn-secondary shrink-0"
      type="button"
      disabled={controller.toggling}
      onclick={() => void controller.togglePause()}
      data-testid="sync-toggle"
    >
      {#if controller.toggling}
        <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
      {:else if controller.paused}
        <Play class="size-4" aria-hidden="true" />
      {:else}
        <Pause class="size-4" aria-hidden="true" />
      {/if}
      {controller.paused ? $_("status_resume") : $_("status_pause")}
    </button>
  {/if}
</section>
