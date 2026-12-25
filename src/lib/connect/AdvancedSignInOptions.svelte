<script lang="ts">
  import ChevronDown from "lucide-svelte/icons/chevron-down";
  import Plus from "lucide-svelte/icons/plus";
  import Trash2 from "lucide-svelte/icons/trash-2";
  import { tick } from "svelte";
  import { _ } from "svelte-i18n";
  import type { AdvancedOptions } from "./advanced-options.svelte";
  import ClientCertificateFields from "./ClientCertificateFields.svelte";
  import { PROXY_HEADER_PROBLEMS } from "./proxy-headers-form.svelte";

  let { options, disabled = false }: { options: AdvancedOptions; disabled?: boolean } = $props();

  const headers = $derived(options.headers);

  let list = $state<HTMLElement | null>(null);
  let addButton = $state<HTMLButtonElement | null>(null);

  async function add() {
    headers.add();
    await tick();
    list?.querySelector<HTMLInputElement>("li:last-child input")?.focus();
  }

  async function remove(id: number) {
    headers.remove(id);
    await tick();
    addButton?.focus();
  }
</script>

<!-- What an Instance behind a reverse proxy needs besides its address. -->
<div data-testid="advanced-sign-in-options">
  <button
    class="link-button flex items-center gap-1"
    type="button"
    aria-expanded={options.open}
    aria-controls="advanced-options"
    onclick={() => (options.open = !options.open)}
  >
    {$_("connect_advanced_options")}
    <ChevronDown class="size-4 transition-transform {options.open ? 'rotate-180' : ''}" aria-hidden="true" />
  </button>
  {#if options.open}
    <div class="mt-3 divide-y divide-border rounded-xl border border-border bg-surface" id="advanced-options">
      <fieldset
        class="p-4"
        aria-labelledby="proxy-headers-title"
        aria-describedby="proxy-headers-hint"
        {disabled}
      >
        <p class="text-[13px] font-medium text-fg" id="proxy-headers-title">{$_("proxy_headers")}</p>
        <p class="hint" id="proxy-headers-hint">{$_("proxy_headers_hint")}</p>
        {#if headers.rows.length > 0}
          <ul class="mt-4 divide-y divide-border border-y border-border" bind:this={list}>
            {#each headers.rows as row (row.id)}
              {@const problem = headers.problem?.rowId === row.id ? headers.problem.kind : null}
              <li class="space-y-3 py-4" data-testid="proxy-header">
                <div>
                  <label class="label" for="proxy-header-name-{row.id}">{$_("proxy_header_name")}</label>
                  <div class="flex items-center gap-2">
                    <input
                      id="proxy-header-name-{row.id}"
                      class="input min-w-0 flex-1 {row.stored ? 'text-muted' : ''}"
                      type="text"
                      autocomplete="off"
                      autocapitalize="off"
                      spellcheck="false"
                      readonly={row.stored}
                      aria-invalid={problem !== null && problem !== "invalidValue"}
                      aria-describedby={problem ? `proxy-header-problem-${row.id}` : undefined}
                      value={row.name}
                      oninput={(event) => headers.edit(row.id, { name: event.currentTarget.value })}
                    />
                    <button
                      class="btn btn-ghost w-9 px-0"
                      type="button"
                      aria-label={$_("proxy_header_remove")}
                      title={$_("proxy_header_remove")}
                      onclick={() => void remove(row.id)}
                    >
                      <Trash2 class="size-4" aria-hidden="true" />
                    </button>
                  </div>
                </div>
                <div>
                  <label class="label" for="proxy-header-value-{row.id}">{$_("proxy_header_value")}</label>
                  <input
                    id="proxy-header-value-{row.id}"
                    class="input"
                    type="password"
                    autocomplete="off"
                    autocapitalize="off"
                    spellcheck="false"
                    placeholder={row.stored ? $_("proxy_header_unchanged") : undefined}
                    aria-invalid={problem === "invalidValue" || problem === "incomplete"}
                    aria-describedby={problem ? `proxy-header-problem-${row.id}` : undefined}
                    value={row.value}
                    oninput={(event) => headers.edit(row.id, { value: event.currentTarget.value })}
                  />
                </div>
                {#if problem}
                  <p
                    class="text-[13px] break-words text-danger"
                    id="proxy-header-problem-{row.id}"
                    role="alert"
                    data-testid="proxy-header-problem"
                  >
                    {$_(PROXY_HEADER_PROBLEMS[problem], { values: { name: row.name.trim() } })}
                  </p>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
        <button class="link-button mt-3 flex items-center gap-1" type="button" bind:this={addButton} onclick={() => void add()}>
          <Plus class="size-4" aria-hidden="true" />
          {$_("proxy_header_add")}
        </button>
      </fieldset>
      <fieldset
        class="p-4"
        aria-labelledby="client-certificate-title"
        aria-describedby="client-certificate-hint"
        {disabled}
      >
        <p class="text-[13px] font-medium text-fg" id="client-certificate-title">{$_("client_certificate")}</p>
        <p class="hint" id="client-certificate-hint">{$_("client_certificate_hint")}</p>
        <ClientCertificateFields form={options.certificate} />
      </fieldset>
    </div>
  {/if}
</div>
