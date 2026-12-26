<script lang="ts">
  // One module per icon: the package barrel would make Vite and Vitest load every icon.
  import ChevronDown from "lucide-svelte/icons/chevron-down";
  import CircleX from "lucide-svelte/icons/circle-x";
  import Info from "lucide-svelte/icons/info";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import LockOpen from "lucide-svelte/icons/lock-open";
  import { untrack } from "svelte";
  import { _ } from "svelte-i18n";
  import AdvancedSignInOptions from "./AdvancedSignInOptions.svelte";
  import type { ConnectController } from "./connect-controller.svelte";
  import OtherUserDialog from "./OtherUserDialog.svelte";
  import ReturnAddressHint from "./ReturnAddressHint.svelte";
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

  let urlInput = $state<HTMLInputElement | null>(null);
  let usernameInput = $state<HTMLInputElement | null>(null);
  let passwordInput = $state<HTMLInputElement | null>(null);
  let codeInput = $state<HTMLInputElement | null>(null);
  let apiKeyInput = $state<HTMLInputElement | null>(null);
  let apiTokenInput = $state<HTMLInputElement | null>(null);
  let ssoButton = $state<HTMLButtonElement | null>(null);
  let openBrowserButton = $state<HTMLButtonElement | null>(null);
  let optionsOpen = $state(false);

  /** The Account the user signs in to again; its address cannot be changed. */
  const account = $derived(controller.account);

  /** The Instance the sign-in goes to; for an Account it is known before the check answers. */
  const target = $derived.by(() => {
    const instance = controller.instance;
    if (instance) return { kind: instance.instanceKind, url: instance.url };
    return account ? { kind: account.kind, url: account.instanceUrl } : null;
  });

  const title = $derived.by(() => {
    if (!controller.atSignIn) return onCancel ? "connect_add_title" : "connect_welcome_title";
    switch (signIn.step) {
      case "password":
        return account ? "connect_again_title" : "signin_heading";
      case "code":
        return "signin_code_heading";
      case "apiKey":
        return "signin_api_key_heading";
      case "apiToken":
        return "signin_api_token_heading";
      case "browser":
        return "signin_sso_heading";
    }
  });

  // Each step starts in its first empty field. A disabled form cannot take the focus, so for an
  // Account this waits for the check.
  $effect(() => {
    if (!controller.atSignIn) {
      urlInput?.focus();
      return;
    }
    if (!controller.canSignIn) return;
    const step = signIn.step;
    untrack(() => {
      // The question about another user keeps the focus.
      if (signIn.otherUser) return;
      if (step === "code") codeInput?.focus();
      else if (step === "apiKey") apiKeyInput?.focus();
      else if (step === "apiToken") apiTokenInput?.focus();
      else if (step === "browser") return;
      else if (signIn.ssoOnly) ssoButton?.focus();
      else if (signIn.username === "") usernameInput?.focus();
      else passwordInput?.focus();
    });
  });

  // The question about the identity provider appears within the browser step.
  $effect(() => {
    if (signIn.providerHosts) openBrowserButton?.focus();
  });

  // The options of a new Account are at the address; those of an Account are in view here.
  $effect(() => {
    if (account && signIn.needsOptions) controller.options.open = true;
  });

  /** Back to the address: it and the username stay, a password, API Key or API Token does not. */
  function changeAddress() {
    signIn.backToPassword();
    optionsOpen = false;
    controller.changeAddress();
  }

  function useKeyOrToken() {
    optionsOpen = false;
    if (signIn.isNgx) signIn.useApiToken();
    else signIn.useApiKey();
  }

  function submitAddress(event: SubmitEvent) {
    event.preventDefault();
    void controller.check();
  }

  function submitSignIn(event: SubmitEvent) {
    event.preventDefault();
    void signIn.submit();
  }
</script>

{#snippet checkMessage()}
  {#if controller.message}
    {@const message = controller.message}
    <div class="alert {message.tone === 'info' ? 'alert-warn' : 'alert-danger'}" role="status" data-testid="connect-message">
      {#if message.tone === "info"}
        <Info class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      {:else}
        <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      {/if}
      <div class="min-w-0 flex-1 font-medium text-fg">{$_(message.key, { values: message.values })}</div>
    </div>
  {/if}
{/snippet}

<!-- Top-aligned so the form does not jump when a message appears. -->
<main class="relative flex min-h-screen justify-center overflow-hidden bg-canvas px-6 pt-[12vh] pb-10" data-testid="app-root">
  <div class="aurora pointer-events-none absolute inset-0 opacity-60" aria-hidden="true"></div>

  <div class="relative w-full max-w-[380px]">
    <header class="mb-8">
      <!-- The welcome names the app itself. -->
      {#if title !== "connect_welcome_title"}
        <p class="mb-1 text-[13px] font-medium text-muted">{$_("app_name")}</p>
      {/if}
      <h1 class="text-[26px] leading-tight font-semibold tracking-[-0.03em] text-fg" id="connect-title">{$_(title)}</h1>
      {#if !controller.atSignIn}
        <p class="mt-2 text-[15px] text-muted">{$_("connect_intro")}</p>
      {:else if account && signIn.step !== "code" && signIn.step !== "browser"}
        <p class="mt-2 text-[15px] break-words text-muted">
          {$_("connect_again_hint", { values: { user: account.displayName } })}
        </p>
      {/if}
    </header>

    {#if !controller.atSignIn}
      <form class="space-y-4" onsubmit={submitAddress} novalidate>
        <div>
          <label class="label" for="instance-url">{$_("connect_url_label")}</label>
          <input
            id="instance-url"
            class="input"
            type="text"
            inputmode="url"
            autocomplete="url"
            autocapitalize="off"
            spellcheck="false"
            placeholder={$_("connect_url_placeholder")}
            aria-describedby="instance-url-hint"
            value={controller.url}
            bind:this={urlInput}
            oninput={(event) => controller.setUrl(event.currentTarget.value)}
          />
          <p class="hint" id="instance-url-hint">{$_("connect_url_hint")}</p>
        </div>
        <AdvancedSignInOptions options={controller.options} />
        <div aria-live="polite">{@render checkMessage()}</div>
        <button class="btn btn-primary w-full" type="submit" disabled={!controller.canCheck}>
          {#if controller.checking}
            <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
            {$_("connect_checking")}
          {:else}
            {$_("connect_continue")}
          {/if}
        </button>
      </form>
    {:else}
      <div class="mb-6 space-y-3">
        {#if target}
          <div class="flex items-center gap-3 rounded-xl border border-border bg-surface px-4 py-2.5 text-sm" data-testid="sign-in-instance">
            <p class="min-w-0 flex-1 break-words text-muted">
              <span class="font-medium text-fg">
                {$_(target.kind === "paperlessNgx" ? "instance_name_paperless_ngx" : "instance_name_paperless_ai")}
              </span>
              · {target.url.replace(/^https:\/\//, "")}
            </p>
            <!-- Nothing may discard a running sign-in: the backend would finish it unseen. -->
            {#if !account}
              <button
                class="link-button shrink-0"
                type="button"
                aria-label={$_("connect_change_label")}
                disabled={signIn.busy}
                onclick={changeAddress}
              >
                {$_("connect_change")}
              </button>
            {/if}
          </div>
        {/if}
        {#if controller.instance && !controller.instance.encrypted}
          <p class="flex gap-2 text-[13px] text-warn" data-testid="not-encrypted">
            <LockOpen class="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
            {$_("signin_not_encrypted")}
          </p>
        {/if}
        <!-- Only for an Account: without one, a failed check stays at the address. -->
        <div class="space-y-3" aria-live="polite">
          {#if controller.checking}
            <p class="flex items-center gap-2 text-[13px] text-muted">
              <LoaderCircle class="size-3.5 animate-spin" aria-hidden="true" />
              {$_("connect_checking")}
            </p>
          {/if}
          {@render checkMessage()}
          {#if controller.message}
            <button class="btn btn-secondary" type="button" onclick={() => void controller.check()}>{$_("connect_retry")}</button>
          {/if}
        </div>
        {#if account}
          <form class="space-y-3" onsubmit={submitAddress} novalidate>
            <AdvancedSignInOptions options={controller.options} disabled={signIn.busy || controller.optionsUnknown} />
            <!-- An edited option has to be checked before the user can sign in. -->
            {#if !controller.instance && !controller.checking && !controller.message}
              <button class="btn btn-secondary" type="submit">{$_("connect_continue")}</button>
            {/if}
          </form>
        {/if}
      </div>

      <form onsubmit={submitSignIn} novalidate>
        <fieldset class="space-y-4" disabled={!controller.canSignIn} aria-labelledby="connect-title" data-testid="sign-in-form">
          {#if signIn.step === "apiToken"}
            <p class="mb-4 text-[0.9rem] leading-relaxed text-muted" id="api-token-hint">{$_("signin_api_token_hint")}</p>
            <div>
              <label class="label" for="api-token">{$_("signin_api_token")}</label>
              <input
                id="api-token"
                class="input"
                type="password"
                autocomplete="off"
                autocapitalize="off"
                spellcheck="false"
                aria-describedby="api-token-hint"
                bind:this={apiTokenInput}
                bind:value={signIn.apiToken}
              />
            </div>
          {:else if signIn.providerHosts}
            <div class="space-y-3 text-[0.9rem]" id="provider-hosts" data-testid="provider-hosts">
              <p class="text-muted">{$_("signin_sso_hosts_label")}</p>
              <ul class="space-y-1 rounded-xl border border-border bg-surface px-4 py-3 font-medium text-fg select-text">
                {#each signIn.providerHosts as host (host)}
                  <li class="break-all">{host}</li>
                {/each}
              </ul>
              <p class="leading-relaxed text-muted">{$_("signin_sso_hosts_hint")}</p>
            </div>
          {:else if signIn.step === "browser"}
            <p class="text-[0.9rem] leading-relaxed text-muted">{$_(signIn.isNgx ? "signin_sso_hint_ngx" : "signin_sso_hint")}</p>
            <p class="flex items-center gap-2 text-sm text-fg" role="status">
              <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
              {$_(signIn.finishing ? "signin_signing_in" : "signin_sso_waiting")}
            </p>
          {:else if signIn.step === "password" && !signIn.ssoOnly}
            <div>
              <label class="label" for="username">{$_("signin_username")}</label>
              <input id="username" class="input" type="text" autocomplete="username" autocapitalize="off" spellcheck="false" bind:this={usernameInput} bind:value={signIn.username} />
            </div>
            <div>
              <label class="label" for="password">{$_("signin_password")}</label>
              <input
                id="password"
                class="input"
                type="password"
                autocomplete="current-password"
                aria-describedby={signIn.isNgx ? "password-hint" : undefined}
                bind:this={passwordInput}
                bind:value={signIn.password}
              />
              {#if signIn.isNgx}<p class="hint" id="password-hint">{$_("signin_password_ngx_hint")}</p>{/if}
            </div>
          {:else if signIn.step === "apiKey"}
            <p class="mb-4 text-[0.9rem] leading-relaxed text-muted">{$_("signin_api_key_hint")}</p>
            <div>
              <label class="label" for="api-key">{$_("signin_api_key")}</label>
              <input
                id="api-key"
                class="input"
                type="password"
                autocomplete="off"
                autocapitalize="off"
                spellcheck="false"
                bind:this={apiKeyInput}
                bind:value={signIn.apiKey}
              />
            </div>
          {:else if signIn.step === "code"}
            <p class="mb-4 text-[0.9rem] text-muted">{$_("signin_code_hint")}</p>
            <div>
              <label class="label" for="two-factor-code">{$_("signin_code")}</label>
              <input
                id="two-factor-code"
                class="input tracking-[0.2em]"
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
                    <button class="btn btn-secondary mt-3 h-8 px-3 text-[0.83rem]" type="button" onclick={useKeyOrToken}>
                      {$_("signin_use_api_key")}
                    </button>
                  {:else if signIn.offersApiToken}
                    <button class="btn btn-secondary mt-3 h-8 px-3 text-[0.83rem]" type="button" onclick={useKeyOrToken}>
                      {$_("signin_use_api_token")}
                    </button>
                  {/if}
                </div>
              </div>
            {/if}
          </div>

          {#if signIn.providerHosts}
            <div class="flex gap-2">
              <button class="btn btn-secondary" type="button" onclick={() => signIn.stopWaiting()}>{$_("connect_cancel")}</button>
              <button
                class="btn btn-primary flex-1"
                type="button"
                aria-describedby="provider-hosts"
                bind:this={openBrowserButton}
                onclick={() => void signIn.continueInBrowser()}
              >
                {$_("signin_sso_open")}
              </button>
            </div>
          {:else if signIn.step === "browser"}
            <div class="flex gap-2">
              <button class="btn btn-secondary" type="button" disabled={signIn.finishing} onclick={() => signIn.stopWaiting()}>{$_("connect_cancel")}</button>
              <button class="btn btn-secondary flex-1" type="button" disabled={signIn.finishing} onclick={() => void signIn.openBrowserAgain()}>
                {$_("signin_sso_open_again")}
              </button>
            </div>
          {:else if signIn.step === "password"}
            {#if !signIn.ssoOnly}
              <button class="btn btn-primary w-full" type="submit" disabled={!signIn.canSubmit}>
                {#if signIn.busy}
                  <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
                  {$_("signin_signing_in")}
                {:else}
                  {$_("signin_submit")}
                {/if}
              </button>
            {/if}
            {#if signIn.singleSignOn === "offered"}
              {#if !signIn.ssoOnly}
                <div class="flex items-center gap-3 text-[13px] text-muted">
                  <span class="h-px flex-1 bg-border"></span>
                  {$_("signin_or")}
                  <span class="h-px flex-1 bg-border"></span>
                </div>
              {/if}
              {#if signIn.isNgx}
                {#each signIn.providers as provider (provider.id)}
                  <button
                    class="btn btn-secondary h-auto min-h-10 w-full py-2 break-words whitespace-normal"
                    type="button"
                    disabled={signIn.busy}
                    onclick={() => void signIn.signInWithBrowser(provider.id)}
                  >
                    {$_("signin_sso_with", { values: { provider: provider.name } })}
                  </button>
                {/each}
              {:else}
                <button
                  class="btn w-full {signIn.ssoOnly ? 'btn-primary' : 'btn-secondary'}"
                  type="button"
                  disabled={signIn.busy}
                  bind:this={ssoButton}
                  onclick={() => void signIn.signInWithBrowser()}
                >
                  {$_("signin_sso")}
                </button>
              {/if}
            {:else if signIn.singleSignOn === "needsHttps"}
              <p class="hint" data-testid="sso-needs-https">{$_("signin_sso_needs_https")}</p>
            {/if}
            <div>
              <button
                class="link-button flex items-center gap-1"
                type="button"
                aria-expanded={optionsOpen}
                aria-controls="sign-in-options"
                onclick={() => (optionsOpen = !optionsOpen)}
              >
                {$_("signin_more_options")}
                <ChevronDown class="size-4 transition-transform {optionsOpen ? 'rotate-180' : ''}" aria-hidden="true" />
              </button>
              {#if optionsOpen}
                <div class="mt-3 space-y-4 rounded-xl border border-border bg-surface p-4" id="sign-in-options">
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
                  <button class="link-button" type="button" disabled={signIn.busy} onclick={useKeyOrToken}>
                    {$_(signIn.isNgx ? "signin_use_api_token" : "signin_use_api_key")}
                  </button>
                </div>
              {/if}
            </div>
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
          {#if signIn.showsReturnAddress}
            <ReturnAddressHint address={signIn.returnAddress} isNgx={signIn.isNgx} />
          {/if}
        </fieldset>
      </form>
    {/if}

    <!-- The browser step has its own Cancel. -->
    {#if onCancel && signIn.step !== "browser"}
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
