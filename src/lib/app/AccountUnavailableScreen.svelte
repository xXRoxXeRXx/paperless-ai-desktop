<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import { _ } from "svelte-i18n";
  import type { Account } from "../tauri/desktop-adapter";
  import SignOutFailed from "./SignOutFailed.svelte";

  let {
    account,
    signingOut,
    signOutFailed,
    onSignOut,
  }: { account: Account; signingOut: boolean; signOutFailed: boolean; onSignOut: () => void } = $props();
</script>

<!-- The signed-in Account's database cannot be opened: nothing of it can be shown. -->
<main class="flex min-h-screen justify-center bg-canvas px-6 pt-[12vh] pb-10" data-testid="account-unavailable">
  <div class="w-full max-w-[420px]">
    <header class="mb-6">
      <p class="text-[13px] font-medium text-muted">{$_("app_name")}</p>
      <h1 class="mt-1 truncate text-[26px] leading-tight font-semibold tracking-[-0.03em] text-fg" title={account.displayName}>
        {account.displayName}
      </h1>
      <p class="mt-1 truncate font-mono text-[0.83rem] text-muted" title={account.instanceUrl}>{account.instanceUrl}</p>
    </header>
    <div class="alert alert-danger" role="alert">
      <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="min-w-0 flex-1">
        <p class="font-medium text-fg">{$_("account_unavailable_title")}</p>
        <p class="mt-1">{$_("account_unavailable_text")}</p>
      </div>
    </div>
    {#if signOutFailed}<SignOutFailed class="mt-3" />{/if}
    <button class="btn btn-secondary mt-5" type="button" disabled={signingOut} onclick={onSignOut}>
      {#if signingOut}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
      {$_("main_sign_out")}
    </button>
  </div>
</main>
