<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import { _ } from "svelte-i18n";
  import SharedFoldersDialog from "../folders/SharedFoldersDialog.svelte";
  import type { AccountSetup } from "./account-setup.svelte";

  let { setup }: { setup: AccountSetup } = $props();

  /** Takes the focus when the step opens, so a keyboard or screen reader starts there. */
  let foldersTitle = $state<HTMLElement>();

  $effect(() => foldersTitle?.focus());

  function submitFolders(event: SubmitEvent) {
    event.preventDefault();
    void setup.copyFolders();
  }
</script>

<!-- The new Account is signed in already; this step ends in its tab. -->
<main class="relative flex min-h-screen justify-center overflow-hidden bg-canvas px-6 pt-[12vh] pb-10" data-testid="account-setup">
  <div class="aurora pointer-events-none absolute inset-0 opacity-60" aria-hidden="true"></div>

  <div class="relative w-full max-w-[440px]">
    {#if setup.ready}
      <h1
        bind:this={foldersTitle}
        id="setup-folders-title"
        tabindex="-1"
        class="text-[26px] leading-tight font-semibold tracking-[-0.03em] text-fg outline-none"
      >
        {$_("setup_folders_title")}
      </h1>
      <p class="mt-2 text-[15px] text-muted" id="setup-folders-hint">
        {$_("setup_folders_hint", { values: { name: setup.session.account.displayName } })}
      </p>
      <form class="mt-6 space-y-4" onsubmit={submitFolders}>
        <!-- A long list scrolls by itself, so "Skip" and "Copy folders" stay visible. -->
        <div
          class="-mx-1 max-h-[45vh] space-y-2 overflow-y-auto px-1 pb-1"
          role="radiogroup"
          aria-labelledby="setup-folders-title"
          aria-describedby="setup-folders-hint"
        >
          {#each setup.sources as { account, folders } (account.id)}
            <label
              class="flex cursor-pointer items-start gap-3 rounded-xl border bg-sheet p-4 transition-colors {setup.sourceId ===
              account.id
                ? 'border-accent'
                : 'border-border hover:border-border-strong'}"
              data-testid="setup-source"
            >
              <input
                class="mt-1 shrink-0"
                type="radio"
                name="setup-source"
                value={account.id}
                disabled={setup.busy}
                bind:group={setup.sourceId}
              />
              <span class="min-w-0 flex-1">
                <span class="block truncate text-[0.9rem] font-semibold text-fg" title={account.displayName}>{account.displayName}</span>
                <span class="block truncate text-[0.8rem] text-muted" title={account.instanceUrl}>{account.instanceUrl}</span>
                {#each folders as folder (folder.id)}
                  <span class="mt-1.5 block text-[0.78rem] break-all text-fg">
                    {folder.path}
                    {#if folder.tag}
                      <span class="block font-sans text-muted">
                        {$_("folder_tag_value", { values: { tag: folder.tag } })}
                      </span>
                    {/if}
                    {#if folder.exclusionPatterns.length > 0}
                      <span class="block font-sans text-muted">
                        {$_("setup_folders_exclusions", { values: { patterns: folder.exclusionPatterns.join(", ") } })}
                      </span>
                    {/if}
                  </span>
                {/each}
              </span>
            </label>
          {/each}
        </div>
        {#if setup.failed}
          <div class="alert alert-danger" role="alert" data-testid="setup-failed">
            <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            <div class="min-w-0 flex-1 font-medium text-fg">{$_("setup_folders_failed")}</div>
          </div>
        {/if}
        <div class="flex gap-2">
          <button class="btn btn-secondary h-10 flex-1" type="button" disabled={setup.busy} onclick={() => setup.skip()}>
            {$_("setup_skip")}
          </button>
          <button class="btn btn-primary h-10 flex-1" type="submit" disabled={setup.busy || setup.sourceId === null}>
            {#if setup.busy}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
            {$_("setup_folders_copy")}
          </button>
        </div>
      </form>
    {/if}
  </div>
</main>

{#if setup.shared.length > 0}
  <SharedFoldersDialog
    shared={setup.shared}
    instanceKind={setup.session.account.kind}
    confirmLabel={$_("shared_folders_copy")}
    busy={setup.busy}
    onConfirm={() => setup.confirmShared()}
    onCancel={() => setup.cancelShared()}
  />
{/if}
