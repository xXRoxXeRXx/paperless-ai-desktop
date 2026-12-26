<script lang="ts">
  import FileKey from "lucide-svelte/icons/file-key";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import Trash2 from "lucide-svelte/icons/trash-2";
  import X from "lucide-svelte/icons/x";
  import { tick } from "svelte";
  import { _, locale } from "svelte-i18n";
  import {
    CERTIFICATE_FILE_PROBLEMS,
    certificateValidity,
    type ClientCertificateForm,
  } from "./client-certificate-form.svelte";

  let { form }: { form: ClientCertificateForm } = $props();

  let passwordInput = $state<HTMLInputElement | null>(null);
  let chooseButton = $state<HTMLButtonElement | null>(null);

  async function choose() {
    await form.choose($_("client_certificate_choose"));
    await tick();
    passwordInput?.focus();
  }

  async function use() {
    const used = await form.use();
    await tick();
    if (used) chooseButton?.focus();
    else passwordInput?.focus();
  }

  async function back(change: () => void) {
    change();
    await tick();
    chooseButton?.focus();
  }

  /** Enter reads the certificate instead of sending the form around it. */
  function onKeydown(event: KeyboardEvent) {
    if (event.key !== "Enter") return;
    event.preventDefault();
    void use();
  }
</script>

{#if form.certificate}
  {@const { info } = form.certificate}
  {@const validity = certificateValidity(info, $locale ?? "en")}
  <div class="mt-3 flex items-center gap-2 border-y border-border py-3" data-testid="client-certificate">
    <div class="min-w-0 flex-1">
      <p class="text-sm font-medium break-words text-fg">{info.subject}</p>
      <p class="text-[13px] {validity.expired ? 'text-danger' : 'text-muted'}">
        {$_(validity.key, { values: validity.values })}
      </p>
    </div>
    <button
      class="btn btn-ghost w-9 px-0"
      type="button"
      aria-label={$_("client_certificate_remove")}
      title={$_("client_certificate_remove")}
      onclick={() => void back(() => form.remove())}
    >
      <Trash2 class="size-4" aria-hidden="true" />
    </button>
  </div>
{/if}
{#if form.file}
  <div class="mt-3 space-y-3" data-testid="client-certificate-file">
    <div class="flex items-center gap-2">
      <p class="min-w-0 flex-1 truncate text-sm font-medium text-fg" title={form.file.path}>{form.file.name}</p>
      <button
        class="btn btn-ghost w-9 px-0"
        type="button"
        aria-label={$_("connect_cancel")}
        title={$_("connect_cancel")}
        onclick={() => void back(() => form.discardFile())}
      >
        <X class="size-4" aria-hidden="true" />
      </button>
    </div>
    <div>
      <label class="label" for="client-certificate-password">{$_("client_certificate_password")}</label>
      <input
        id="client-certificate-password"
        class="input"
        type="password"
        autocomplete="off"
        autocapitalize="off"
        spellcheck="false"
        aria-invalid={form.problem === "wrongPassword"}
        aria-describedby={form.problem ? "client-certificate-problem" : undefined}
        value={form.password}
        bind:this={passwordInput}
        oninput={(event) => form.setPassword(event.currentTarget.value)}
        onkeydown={onKeydown}
      />
    </div>
    {#if form.problem}
      <p
        class="text-[13px] text-danger"
        id="client-certificate-problem"
        role="alert"
        data-testid="client-certificate-problem"
      >
        {$_(CERTIFICATE_FILE_PROBLEMS[form.problem])}
      </p>
    {/if}
    <button class="btn btn-secondary" type="button" disabled={form.reading} onclick={() => void use()}>
      {#if form.reading}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
      {$_("client_certificate_use")}
    </button>
  </div>
{/if}
<button class="link-button mt-3 flex items-center gap-1" type="button" bind:this={chooseButton} onclick={() => void choose()}>
  <FileKey class="size-4" aria-hidden="true" />
  {$_("client_certificate_choose")}
</button>
