<script lang="ts">
  // One module per icon: the package barrel would make Vite and Vitest load every icon.
  import CircleCheck from "lucide-svelte/icons/circle-check";
  import CircleX from "lucide-svelte/icons/circle-x";
  import Info from "lucide-svelte/icons/info";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import LockOpen from "lucide-svelte/icons/lock-open";
  import { _ } from "svelte-i18n";
  import type { ConnectController } from "./connect-controller.svelte";
  import OtherUserDialog from "./OtherUserDialog.svelte";
  import { DEVICE_NAME_MAX_LENGTH, type SignInController } from "./sign-in-controller.svelte";

  let {
    controller,
    signIn,
    onCancel,
  }: {
    controller: ConnectController;
    signIn: SignInController;
    /** Set while there are Accounts: goes back to the one that was open. */
    onCancel?: () => void;
  } = $props();

  let codeInput = $state<HTMLInputElement | null>(null);
  let apiKeyInput = $state<HTMLInputElement | null>(null);
  let apiTokenInput = $state<HTMLInputElement | null>(null);

  /** The Account the user signs in to again; its address cannot be changed. */
  const account = $derived(controller.account);

  const alertClass = { success: "alert-success", info: "alert-warn", danger: "alert-danger" } as const;

  $effect(() => {
    if (signIn.step === "code") codeInput?.focus();
    else if (signIn.step === "apiKey") apiKeyInput?.focus();
    else if (signIn.step === "apiToken") apiTokenInput?.focus();
  });

  function submitAddress(event: SubmitEvent) {
    event.preventDefault();
    void controller.check();
  }

  function submitSignIn(event: SubmitEvent) {
    event.preventDefault();
    void signIn.submit();
  }
</script>

<!-- Top-aligned so the form does not jump when a message appears. -->
<main class="relative flex min-h-screen justify-center overflow-hidden bg-canvas px-6 pt-[12vh] pb-10" data-testid="app-root">
  <div class="aurora pointer-events-none absolute inset-0 opacity-60" aria-hidden="true"></div>

  <div class="relative w-full max-w-[380px]">
    <header class="mb-8">
      <p class="text-[13px] font-medium text-muted">{$_("app_name")}</p>
      <h1 class="mt-1 text-[26px] leading-tight font-semibold tracking-[-0.03em] text-fg">
        {$_(account ? "connect_again_title" : "connect_title")}
      </h1>
      <p class="mt-2 text-[15px] break-words text-muted">
        {account
          ? $_("connect_again_hint", { values: { name: account.name, user: account.displayName } })
          : $_("home_tagline")}
      </p>
    </header>

    <!-- Nothing here may discard a running sign-in: the backend would finish it unseen. -->
    <form class="space-y-3" onsubmit={submitAddress} novalidate>
      <div>
        <label class="label" for="instance-url">{$_("connect_url_label")}</label>
        <div class="flex gap-2">
          <input
            id="instance-url"
            class="input read-only:bg-surface-2 read-only:text-muted"
            type="text"
            readonly={account !== null}
            inputmode="url"
            autocomplete="url"
            autocapitalize="off"
            spellcheck="false"
            placeholder={$_("connect_url_placeholder")}
            aria-describedby="instance-url-hint"
            value={controller.url}
            disabled={signIn.busy}
            oninput={(event) => controller.setUrl(event.currentTarget.value)}
          />
          <button class="btn btn-secondary h-10" type="submit" disabled={!controller.canCheck || signIn.busy}>
            {#if controller.checking}
              <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
              {$_("connect_checking")}
            {:else}
              {$_("connect_check")}
            {/if}
          </button>
        </div>
        <p class="hint" id="instance-url-hint">
          {$_(account ? "connect_url_fixed_hint" : "connect_url_hint")}
        </p>
      </div>

      <div aria-live="polite">
        {#if controller.message}
          {@const message = controller.message}
          <div class="alert {alertClass[message.tone]}" role="status" data-testid="connect-message">
            {#if message.tone === "success"}
              <CircleCheck class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            {:else if message.tone === "info"}
              <Info class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            {:else}
              <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            {/if}
            <div class="min-w-0 flex-1 text-fg/90">
              <div class="font-medium text-fg">{$_(message.key, { values: message.values })}</div>
              {#if controller.instance}
                {@const instance = controller.instance}
                <div class="mt-0.5 text-[0.83rem] text-muted">
                  {#if instance.version === null}
                    {$_("connect_ngx_version_later")}
                  {:else}
                    {$_("connect_version", { values: { version: instance.version } })}
                  {/if}
                  · {instance.url}
                </div>
              {/if}
            </div>
          </div>
        {/if}

        {#if controller.instance && !controller.instance.encrypted}
          <div class="alert alert-warn mt-3" data-testid="not-encrypted">
            <LockOpen class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            <div class="min-w-0 flex-1 text-fg/90">
              <div class="font-medium text-fg">{$_("connect_not_encrypted")}</div>
              <div class="mt-0.5 text-[0.83rem] leading-relaxed">{$_("connect_not_encrypted_hint")}</div>
            </div>
          </div>
        {/if}
      </div>
    </form>

    <form class="mt-8 border-t border-border pt-6" onsubmit={submitSignIn} novalidate>
      <fieldset class="space-y-4" disabled={!controller.canSignIn} data-testid="sign-in-form">
        {#if signIn.step === "apiToken"}
          <legend class="mb-1 text-[15px] font-semibold text-fg">{$_("signin_api_token_heading")}</legend>
          <p class="mb-4 text-[0.9rem] leading-relaxed text-muted" id="api-token-hint">{$_("signin_api_token_hint")}</p>
          <div>
            <label class="label" for="api-token">{$_("signin_api_token")}</label>
            <input
              id="api-token"
              class="input font-mono"
              type="password"
              autocomplete="off"
              autocapitalize="off"
              spellcheck="false"
              aria-describedby="api-token-hint"
              bind:this={apiTokenInput}
              bind:value={signIn.apiToken}
            />
          </div>
        {:else if signIn.step === "password"}
          <legend class="mb-4 text-[15px] font-semibold text-fg">{$_("signin_heading")}</legend>
          <div>
            <label class="label" for="username">{$_("signin_username")}</label>
            <input id="username" class="input" type="text" autocomplete="username" autocapitalize="off" spellcheck="false" bind:value={signIn.username} />
          </div>
          <div>
            <label class="label" for="password">{$_("signin_password")}</label>
            <input
              id="password"
              class="input"
              type="password"
              autocomplete="current-password"
              aria-describedby={signIn.isNgx ? "password-hint" : undefined}
              bind:value={signIn.password}
            />
            {#if signIn.isNgx}<p class="hint" id="password-hint">{$_("signin_password_ngx_hint")}</p>{/if}
          </div>
          <!-- Paperless-ngx has one API Token per user, not one per device. -->
          {#if !signIn.isNgx}
            <div>
              <label class="label" for="device-name">{$_("signin_device_name")}</label>
              <input
                id="device-name"
                class="input"
                type="text"
                autocomplete="off"
                spellcheck="false"
                maxlength={DEVICE_NAME_MAX_LENGTH}
                aria-describedby="device-name-hint"
                value={signIn.deviceName}
                oninput={(event) => signIn.setDeviceName(event.currentTarget.value)}
              />
              <p class="hint" id="device-name-hint">{$_("signin_device_name_hint")}</p>
            </div>
          {/if}
        {:else if signIn.step === "apiKey"}
          <legend class="mb-1 text-[15px] font-semibold text-fg">{$_("signin_api_key_heading")}</legend>
          <p class="mb-4 text-[0.9rem] leading-relaxed text-muted">{$_("signin_api_key_hint")}</p>
          <div>
            <label class="label" for="api-key">{$_("signin_api_key")}</label>
            <input
              id="api-key"
              class="input font-mono"
              type="password"
              autocomplete="off"
              autocapitalize="off"
              spellcheck="false"
              bind:this={apiKeyInput}
              bind:value={signIn.apiKey}
            />
          </div>
        {:else}
          <legend class="mb-1 text-[15px] font-semibold text-fg">{$_("signin_code_heading")}</legend>
          <p class="mb-4 text-[0.9rem] text-muted">{$_("signin_code_hint")}</p>
          <div>
            <label class="label" for="two-factor-code">{$_("signin_code")}</label>
            <input
              id="two-factor-code"
              class="input font-mono tracking-[0.2em]"
              type="text"
              inputmode="numeric"
              autocomplete="one-time-code"
              spellcheck="false"
              bind:this={codeInput}
              bind:value={signIn.code}
            />
          </div>
        {/if}

        <div aria-live="polite">
          {#if signIn.message}
            {@const message = signIn.message}
            <div class="alert alert-danger" role="alert" data-testid="sign-in-message">
              <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
              <div class="min-w-0 flex-1">
                <div class="font-medium text-fg">{"text" in message ? message.text : $_(message.key, { values: message.values })}</div>
                {#if signIn.offersApiKey}
                  <button class="btn btn-secondary mt-3 h-8 px-3 text-[0.83rem]" type="button" onclick={() => signIn.useApiKey()}>
                    {$_("signin_use_api_key")}
                  </button>
                {:else if signIn.offersApiToken}
                  <button class="btn btn-secondary mt-3 h-8 px-3 text-[0.83rem]" type="button" onclick={() => signIn.useApiToken()}>
                    {$_("signin_use_api_token")}
                  </button>
                {/if}
              </div>
            </div>
          {/if}
        </div>

        {#if signIn.step === "password"}
          <button class="btn btn-primary w-full" type="submit" disabled={!signIn.canSubmit}>
            {#if signIn.busy}
              <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
              {$_("signin_signing_in")}
            {:else}
              {$_("signin_submit")}
            {/if}
          </button>
          {#if !controller.canSignIn}
            <p class="hint text-center">{$_("signin_check_first")}</p>
          {/if}
          <p class="text-center">
            {#if signIn.isNgx}
              <button class="link-button" type="button" disabled={signIn.busy} onclick={() => signIn.useApiToken()}>{$_("signin_use_api_token")}</button>
            {:else}
              <button class="link-button" type="button" disabled={signIn.busy} onclick={() => signIn.useApiKey()}>{$_("signin_use_api_key")}</button>
            {/if}
          </p>
        {:else if signIn.step === "apiKey" || signIn.step === "apiToken"}
          <button class="btn btn-primary w-full" type="submit" disabled={!signIn.canSubmit}>
            {#if signIn.busy}
              <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
              {$_("signin_signing_in")}
            {:else}
              {$_("signin_submit")}
            {/if}
          </button>
          <p class="text-center">
            <button class="link-button" type="button" disabled={signIn.busy} onclick={() => signIn.usePassword()}>{$_("signin_use_password")}</button>
          </p>
        {:else}
          <div class="flex gap-2">
            <button class="btn btn-secondary" type="button" disabled={signIn.busy} onclick={() => signIn.backToPassword()}>{$_("signin_back")}</button>
            <button class="btn btn-primary flex-1" type="submit" disabled={!signIn.canSubmit}>
              {#if signIn.busy}
                <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
                {$_("signin_signing_in")}
              {:else}
                {$_("signin_code_submit")}
              {/if}
            </button>
          </div>
        {/if}
      </fieldset>
    </form>

    {#if onCancel}
      <p class="mt-4 text-center">
        <button class="link-button" type="button" disabled={signIn.busy} onclick={onCancel} data-testid="connect-cancel">
          {$_("connect_cancel")}
        </button>
      </p>
    {/if}
  </div>
</main>

{#if signIn.otherUser && account}
  <OtherUserDialog
    {account}
    otherUser={signIn.otherUser}
    busy={signIn.busy}
    onAccept={() => void signIn.acceptOtherUser()}
    onDecline={() => void signIn.declineOtherUser()}
  />
{/if}
