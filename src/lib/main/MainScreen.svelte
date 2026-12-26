<script lang="ts">
  import { _ } from "svelte-i18n";
  import type { AccountSession } from "../accounts/account-session.svelte";
  import type { AppController } from "../app/app-controller.svelte";
  import type { AboutController } from "../settings/about-controller.svelte";
  import InfoView from "../settings/InfoView.svelte";
  import type { LogsController } from "../settings/logs-controller.svelte";
  import SettingsView from "../settings/SettingsView.svelte";
  import type { SettingsController } from "../settings/settings-controller.svelte";
  import type { UpdateController } from "../update/update-controller.svelte";
  import AccountScreen from "./AccountScreen.svelte";
  import { APP_PAGES } from "./navigation";
  import Sidebar from "./Sidebar.svelte";

  let {
    app,
    logs,
    settings,
    about,
    updates,
    onAddAccount,
    onSignInAgain,
  }: {
    app: AppController;
    logs: LogsController;
    settings: SettingsController;
    about: AboutController;
    updates: UpdateController;
    onAddAccount: () => void;
    onSignInAgain: (session: AccountSession) => void;
  } = $props();

  const title = $derived(APP_PAGES.find(({ page }) => page === app.page)?.label);
</script>

<!-- The main window: the sidebar on the left; on the right the open Account or a page of the app. -->
<div class="flex h-screen overflow-hidden bg-canvas" data-testid="app-root">
  <Sidebar {app} {onAddAccount} />

  {#if app.page === "account" && app.selected}
    {@const session = app.selected}
    <!-- Another Account gets a new screen, so nothing typed or scrolled in this one stays. -->
    {#key session.id}
      <AccountScreen
        {session}
        alreadyAdded={app.alreadyAdded}
        onDismiss={() => (app.alreadyAdded = false)}
        {onAddAccount}
        onSignInAgain={() => onSignInAgain(session)}
      />
    {/key}
  {:else}
    {#key app.page}
      <div class="flex min-w-0 flex-1 flex-col">
        <header class="flex h-14 shrink-0 items-center px-8">
          <h1 class="text-[19px] font-semibold tracking-tight text-fg">{title ? $_(title) : ""}</h1>
        </header>
        <!-- `relative` keeps absolutely positioned content (`sr-only` inputs) from scrolling the window as well. -->
        <main class="relative min-h-0 flex-1 overflow-y-auto overscroll-none px-8 pt-2 pb-10">
          <div class="mx-auto w-full max-w-[760px]">
            {#if app.page === "settings"}
              <SettingsView controller={settings} {updates} />
            {:else}
              <InfoView {about} {logs} />
            {/if}
          </div>
        </main>
      </div>
    {/key}
  {/if}
</div>
