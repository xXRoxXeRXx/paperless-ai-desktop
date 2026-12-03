<script lang="ts">
  // One module per icon: the package barrel would make Vite and Vitest load every icon.
  import CircleCheck from "lucide-svelte/icons/circle-check";
  import CircleX from "lucide-svelte/icons/circle-x";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import LockOpen from "lucide-svelte/icons/lock-open";
  import { _ } from "svelte-i18n";
  import type { ConnectController, ConnectedInstance } from "./connect-controller.svelte";

  let {
    controller,
    onSignIn,
  }: {
    controller: ConnectController;
    /** Called with the checked Instance and the credentials. */
    onSignIn?: (instance: ConnectedInstance, username: string, password: string) => void;
  } = $props();

  let username = $state("");
  let password = $state("");

  function submitAddress(event: SubmitEvent) {
    event.preventDefault();
    void controller.check();
  }

  function submitSignIn(event: SubmitEvent) {
    event.preventDefault();
    if (controller.instance) onSignIn?.(controller.instance, username, password);
  }
</script>

<!-- Top-aligned so the form does not jump when a message appears. -->
<main class="relative flex min-h-screen justify-center overflow-hidden bg-canvas px-6 pt-[12vh] pb-10" data-testid="app-root">
  <div class="aurora pointer-events-none absolute inset-0 opacity-60" aria-hidden="true"></div>

  <div class="relative w-full max-w-[380px]">
    <header class="mb-8">
      <p class="text-[13px] font-medium text-muted">{$_("app_name")}</p>
      <h1 class="mt-1 text-[26px] leading-tight font-semibold tracking-[-0.03em] text-fg">{$_("connect_title")}</h1>
      <p class="mt-2 text-[15px] text-muted">{$_("home_tagline")}</p>
    </header>

    <form class="space-y-3" onsubmit={submitAddress} novalidate>
      <div>
        <label class="label" for="instance-url">{$_("connect_url_label")}</label>
        <div class="flex gap-2">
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
            oninput={(event) => controller.setUrl(event.currentTarget.value)}
          />
          <button class="btn btn-secondary h-10" type="submit" disabled={!controller.canCheck}>
            {#if controller.checking}
              <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
              {$_("connect_checking")}
            {:else}
              {$_("connect_check")}
            {/if}
          </button>
        </div>
        <p class="hint" id="instance-url-hint">{$_("connect_url_hint")}</p>
      </div>

      <div aria-live="polite">
        {#if controller.message}
          {@const message = controller.message}
          <div class="alert {message.tone === 'success' ? 'alert-success' : 'alert-danger'}" role="status" data-testid="connect-message">
            {#if message.tone === "success"}
              <CircleCheck class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            {:else}
              <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            {/if}
            <div class="min-w-0 flex-1 text-fg/90">
              <div class="font-medium text-fg">{$_(message.key, { values: message.values })}</div>
              {#if controller.instance}
                <div class="mt-0.5 text-[0.83rem] text-muted">
                  {$_("connect_version", { values: { version: controller.instance.version } })} · {controller.instance.url}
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

    <form class="mt-8 border-t border-border pt-6" onsubmit={submitSignIn}>
      <fieldset class="space-y-4" disabled={!controller.canSignIn} data-testid="sign-in-form">
        <legend class="mb-4 text-[15px] font-semibold text-fg">{$_("signin_heading")}</legend>
        <div>
          <label class="label" for="username">{$_("signin_username")}</label>
          <input id="username" class="input" type="text" autocomplete="username" autocapitalize="off" spellcheck="false" bind:value={username} />
        </div>
        <div>
          <label class="label" for="password">{$_("signin_password")}</label>
          <input id="password" class="input" type="password" autocomplete="current-password" bind:value={password} />
        </div>
        <button class="btn btn-primary w-full" type="submit">{$_("signin_submit")}</button>
        {#if !controller.canSignIn}
          <p class="hint text-center">{$_("signin_check_first")}</p>
        {/if}
      </fieldset>
    </form>
  </div>
</main>
