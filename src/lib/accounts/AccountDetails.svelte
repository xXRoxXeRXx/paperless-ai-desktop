<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import LogIn from "lucide-svelte/icons/log-in";
  import { onMount } from "svelte";
  import { _, locale } from "svelte-i18n";
  import { certificateValidity } from "../connect/client-certificate-form.svelte";
  import SwitchRow from "../settings/SwitchRow.svelte";
  import type { AccountSession } from "./account-session.svelte";
  import AccountNameField from "./AccountNameField.svelte";
  import RemoveAccountButton from "./RemoveAccountButton.svelte";
  import SignOutButton from "./SignOutButton.svelte";

  let { session, onSignInAgain }: { session: AccountSession; onSignInAgain?: () => void } = $props();

  // The archive mode and version are read each time the page opens.
  onMount(() => {
    void session.instance.load();
    void session.loadOptions();
  });

  const account = $derived(session.account);
  const instance = $derived(session.instance);
  const archiveMode = $derived(instance.info?.archiveMode ?? null);
  const proxyHeaderNames = $derived(session.options?.proxyHeaderNames ?? []);
  const certificate = $derived(session.options?.clientCertificate ?? null);
  const ngxVersion = $derived(instance.info?.kind === "paperlessNgx" ? (instance.info.version ?? "") : null);

  const row = "grid gap-1 px-4 py-3 sm:grid-cols-[180px_1fr] sm:items-center sm:gap-4";
  const term = "text-[0.83rem] text-muted";
  const value = "min-w-0 text-[0.88rem] text-fg";
</script>

<!-- The Account page: who is signed in where, the Account's own settings, signing out and removing it. -->
<section aria-label={$_("nav_account")} data-testid="account-details">
  <div class="rounded-xl border border-border bg-sheet">
    <dl class="divide-y divide-border">
      <div class={row}>
        <dt class={term}>{$_("settings_account_name")}</dt>
        <dd class={value}><AccountNameField {session} /></dd>
      </div>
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
        <dd class="{value} truncate text-[0.83rem]" data-testid="settings-account-instance">
          {account.instanceUrl}
        </dd>
      </div>
      {#if session.state === "signedIn" && proxyHeaderNames.length > 0}
        <div class={row}>
          <dt class={term}>{$_("proxy_headers")}</dt>
          <!-- Only the names: the values are secret. -->
          <dd class="{value} flex items-center gap-3 text-[0.83rem]">
            <span class="min-w-0 flex-1 break-words" data-testid="settings-account-proxy-headers">
              {proxyHeaderNames.join(", ")}
            </span>
            <button class="link-button shrink-0" type="button" onclick={() => onSignInAgain?.()}>
              {$_("status_sign_in_again")}
            </button>
          </dd>
        </div>
      {/if}
      {#if session.state === "signedIn" && certificate}
        {@const validity = certificateValidity(certificate, $locale ?? "en")}
        <div class={row}>
          <dt class={term}>{$_("client_certificate")}</dt>
          <dd class="{value} flex items-center gap-3 text-[0.83rem]">
            <span class="min-w-0 flex-1 break-words" data-testid="settings-account-certificate">
              {certificate.subject}
              <span class="block {validity.expired ? 'text-danger' : 'text-muted'}">
                {$_(validity.key, { values: validity.values })}
              </span>
            </span>
            <button class="link-button shrink-0" type="button" onclick={() => onSignInAgain?.()}>
              {$_("status_sign_in_again")}
            </button>
          </dd>
        </div>
      {/if}
      <div class={row}>
        <dt class={term}>
          {$_(account.kind === "paperlessNgx" ? "settings_account_archive" : "settings_account_mode")}
        </dt>
        <dd class={value} data-testid="settings-account-mode">
          {#if !instance.loaded}
            <span class="text-faint">…</span>
          {:else if ngxVersion !== null}
            <span class="rounded-full border border-border bg-surface-2 px-2 py-0.5 text-[0.75rem] font-medium text-muted">
              {ngxVersion ? $_("main_kind_ngx", { values: { version: ngxVersion } }) : $_("main_kind_ngx_unknown")}
            </span>
          {:else if archiveMode === "builtin"}
            <span class="rounded-full border border-border bg-surface-2 px-2 py-0.5 text-[0.75rem] font-medium text-muted">
              {$_("main_mode_builtin")}
            </span>
          {:else}
            <span class="text-muted">{$_("settings_account_mode_unknown")}</span>
          {/if}
        </dd>
      </div>
      {#if account.kind === "paperlessAi"}
        <div class={row}>
          <dt class={term}>{$_("settings_account_version")}</dt>
          <dd class="{value} tabular-nums" data-testid="settings-account-version">
            {instance.loaded ? (instance.info?.version ?? $_("settings_about_unknown")) : "…"}
          </dd>
        </div>
      {/if}
    </dl>
    {#if instance.info?.kind === "paperlessNgx"}
      <SwitchRow
        class="border-t border-border"
        id="settings-tika"
        title={$_("settings_tika")}
        hint={$_("settings_tika_hint")}
        checked={instance.info.tikaEnabled}
        onChange={(checked) => instance.setTikaEnabled(checked)}
      />
      {#if instance.tikaSaveFailed}
        <div class="alert alert-danger mx-4 mb-4" role="alert" data-testid="settings-tika-failed">
          <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          <div class="min-w-0 flex-1 font-medium text-fg">{$_("settings_tika_failed")}</div>
        </div>
      {/if}
    {/if}
    <div class="flex flex-wrap items-center gap-3 rounded-b-xl border-t border-border bg-surface-2/70 px-4 py-3">
      {#if session.state === "signedOut"}
        <p class="hint min-w-0 flex-1 basis-64">{$_("status_signed_out_hint")}</p>
        <button class="btn btn-primary" type="button" onclick={() => onSignInAgain?.()}>
          <LogIn class="size-4" aria-hidden="true" />
          {$_("status_sign_in_again")}
        </button>
      {:else}
        <p class="hint min-w-0 flex-1 basis-64">{$_("settings_sign_out_hint")}</p>
        <SignOutButton {session} />
      {/if}
    </div>
  </div>
  <div class="mt-5 flex flex-wrap items-center gap-3 rounded-xl border border-border bg-sheet px-4 py-3">
    <p class="hint min-w-0 flex-1 basis-64">{$_("remove_account_hint")}</p>
    <RemoveAccountButton {session} />
  </div>
</section>
