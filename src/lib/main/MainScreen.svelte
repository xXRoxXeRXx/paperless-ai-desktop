<script lang="ts">
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import LogOut from "lucide-svelte/icons/log-out";
  import { _ } from "svelte-i18n";
  import WatchedFoldersSection from "../folders/WatchedFoldersSection.svelte";
  import type { WatchedFoldersController } from "../folders/watched-folders-controller.svelte";
  import type { Account } from "../tauri/desktop-adapter";

  let {
    account,
    folders,
    signingOut = false,
    onSignOut,
  }: {
    account: Account;
    folders: WatchedFoldersController;
    signingOut?: boolean;
    onSignOut?: () => void;
  } = $props();
</script>

<!-- The main window: the signed-in Account and its Instance, then the Watched Folders. -->
<main class="min-h-screen bg-canvas px-6 py-8" data-testid="app-root">
  <div class="mx-auto w-full max-w-[720px]">
    <p class="text-[13px] font-medium text-muted">{$_("app_name")}</p>
    <header class="mt-3 flex items-center gap-3 rounded-xl border border-border bg-sheet p-4 shadow-card" data-testid="account-header">
      <div
        class="grid size-10 shrink-0 place-items-center rounded-full bg-accent-soft text-[15px] font-semibold text-accent-text"
        aria-hidden="true"
      >
        {account.displayName.trim().charAt(0).toUpperCase()}
      </div>
      <div class="min-w-0 flex-1">
        <p class="text-[0.8rem] text-muted">{$_("main_signed_in_as")}</p>
        <p class="truncate text-[15px] font-semibold text-fg" data-testid="account-name">{account.displayName}</p>
        <p class="truncate font-mono text-[0.8rem] text-muted" data-testid="account-instance">{account.instanceUrl}</p>
      </div>
      <button class="btn btn-secondary" type="button" disabled={signingOut} onclick={() => onSignOut?.()}>
        {#if signingOut}
          <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
        {:else}
          <LogOut class="size-4" aria-hidden="true" />
        {/if}
        {$_("main_sign_out")}
      </button>
    </header>
    <WatchedFoldersSection controller={folders} />
  </div>
</main>
