<script lang="ts">
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import Pencil from "lucide-svelte/icons/pencil";
  import { tick } from "svelte";
  import { _ } from "svelte-i18n";
  import AccountActionFailed from "./AccountActionFailed.svelte";
  import type { AccountSession } from "./account-session.svelte";

  let { session }: { session: AccountSession } = $props();

  // Only here, so leaving the page discards a name that was not saved.
  let editing = $state(false);
  let draft = $state("");
  let saving = $state(false);
  let failed = $state(false);
  let input = $state<HTMLInputElement>();
  let renameButton = $state<HTMLButtonElement>();

  async function edit() {
    draft = session.account.name;
    failed = false;
    editing = true;
    await tick();
    input?.focus();
    input?.select();
  }

  async function close() {
    editing = false;
    await tick();
    renameButton?.focus();
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (saving) return;
    saving = true;
    failed = false;
    try {
      await session.rename(draft);
      await close();
    } catch {
      failed = true;
    } finally {
      saving = false;
    }
  }

  function cancelOnEscape(event: KeyboardEvent) {
    if (event.key !== "Escape" || saving) return;
    event.preventDefault();
    void close();
  }
</script>

<!-- The Account Name, and changing it in place. -->
{#if editing}
  <form class="min-w-0" onsubmit={save} novalidate data-testid="account-rename-form">
    <div class="flex flex-wrap items-center gap-2">
      <!-- Read-only instead of disabled while saving: it keeps the focus for another try. -->
      <input
        bind:this={input}
        class="input h-9 min-w-0 flex-1 basis-48"
        type="text"
        autocomplete="off"
        placeholder={session.account.displayName}
        aria-label={$_("setup_name_label")}
        aria-describedby="account-rename-hint"
        readonly={saving}
        onkeydown={cancelOnEscape}
        bind:value={draft}
      />
      <button class="btn btn-secondary" type="button" disabled={saving} onclick={() => void close()}>
        {$_("rename_account_cancel")}
      </button>
      <button class="btn btn-primary" type="submit" disabled={saving}>
        {#if saving}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
        {$_("rename_account_save")}
      </button>
    </div>
    <p class="hint" id="account-rename-hint">{$_("setup_name_empty")}</p>
    {#if failed}
      <AccountActionFailed class="mt-3" message="rename_account_failed" testid="account-rename-failed" />
    {/if}
  </form>
{:else}
  <div class="flex min-w-0 items-center gap-3">
    <span class="min-w-0 flex-1 truncate font-medium" title={session.account.name} data-testid="settings-account-name">
      {session.account.name}
    </span>
    <button
      bind:this={renameButton}
      class="btn btn-secondary"
      type="button"
      onclick={() => void edit()}
      data-testid="account-rename"
    >
      <Pencil class="size-4" aria-hidden="true" />
      {$_("rename_account")}
    </button>
  </div>
{/if}
