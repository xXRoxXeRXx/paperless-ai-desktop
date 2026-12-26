<script lang="ts">
  import CircleCheck from "lucide-svelte/icons/circle-check";
  import CircleX from "lucide-svelte/icons/circle-x";
  import Clock from "lucide-svelte/icons/clock";
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import { _ } from "svelte-i18n";
  import { instanceNameKey } from "../instance/instance-name";
  import type { SendRefusal, SyncStatus } from "../tauri/desktop-adapter";
  import Modal from "../ui/Modal.svelte";
  import type { SendController } from "./send-controller.svelte";

  let { controller }: { controller: SendController } = $props();

  const REFUSALS: Record<SendRefusal["kind"], string> = {
    notFound: "send_refused_not_found",
    folder: "send_refused_folder",
    unsupportedType: "send_refused_unsupported",
    hiddenOrTemporary: "send_refused_hidden",
    unreadable: "failure_unreadable",
  };

  /** Why the files wait, for the states that hold them up. */
  const WAITING: Partial<Record<SyncStatus, string>> = {
    paused: "send_waiting_paused",
    offline: "send_waiting_offline",
    httpRefused: "send_waiting_http_refused",
    proxyRefused: "send_waiting_proxy_refused",
    clientCertificateMissing: "send_waiting_certificate",
    clientCertificateRefused: "send_waiting_certificate",
    clientCertificateExpired: "send_waiting_certificate",
    signInRequired: "send_waiting_sign_in",
    companionMode: "send_waiting_companion_mode",
  };

  const view = $derived(controller.view);
  const waiting = $derived(controller.heldUpBy && WAITING[controller.heldUpBy]);
  /** The dialog stays open from step to step; the button that goes on takes the focus each time. */
  let next = $state<HTMLElement>();

  $effect(() => {
    if (view) next?.focus();
  });

  function fileName(path: string): string {
    return path.split(/[\\/]/).at(-1) || path;
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    void controller.confirm();
  }
</script>

<!-- Files the user sent from the file manager: to which Account, and what became of them. -->
<Modal size="md" busy={view?.kind === "sending"} onCancel={() => controller.close()} testid="send-dialog">
  {#snippet title()}{$_("send_title")}{/snippet}
  {#snippet subtitle()}
    {#if view && "session" in view}
      <p class="truncate text-[0.8rem] text-muted" title={view.session.account.displayName} data-testid="send-account">
        {view.session.account.displayName}
      </p>
    {/if}
  {/snippet}

  <div class="mt-3 space-y-3 text-sm leading-relaxed text-fg" aria-live="polite">
    {#if view?.kind === "noAccount"}
      <p data-testid="send-no-account">{$_("send_no_account")}</p>
    {:else if view?.kind === "choose"}
      <p id="send-question">{$_("send_choose", { values: { count: controller.paths.length } })}</p>
      <ul class="max-h-[18vh] overflow-y-auto text-[0.8rem] text-muted">
        {#each controller.paths as path (path)}
          <li class="truncate" title={path}>{fileName(path)}</li>
        {/each}
      </ul>
      <form id="send-form" onsubmit={submit}>
        <div class="-mx-1 max-h-[36vh] space-y-2 overflow-y-auto px-1 pb-1" role="radiogroup" aria-labelledby="send-question">
          {#each controller.accounts as { id, account, state } (id)}
            {@const available = state === "signedIn"}
            <label
              class="flex items-start gap-3 rounded-xl border bg-sheet px-4 py-3 transition-colors {!available
                ? 'cursor-not-allowed border-border'
                : controller.accountId === id
                  ? 'cursor-pointer border-accent'
                  : 'cursor-pointer border-border hover:border-border-strong'}"
              data-testid="send-to"
            >
              <input
                class="mt-1 shrink-0"
                type="radio"
                name="send-to"
                value={id}
                disabled={!available}
                bind:group={controller.accountId}
              />
              <span class="min-w-0 flex-1">
                <span class="block truncate text-[0.9rem] font-semibold {available ? 'text-fg' : 'text-muted'}" title={account.displayName}>{account.displayName}</span>
                <span class="block truncate text-[0.8rem] text-muted" title={account.instanceUrl}>{account.instanceUrl}</span>
                {#if !available}
                  <span class="mt-1 block text-[0.8rem] text-fg">
                    {$_(state === "signedOut" ? "account_unavailable_signed_out" : "account_unavailable_title")}
                  </span>
                {/if}
              </span>
            </label>
          {/each}
        </div>
      </form>
    {:else if view?.kind === "sending"}
      <p class="flex items-center gap-2 text-muted">
        <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
        {$_("send_sending")}
      </p>
    {:else if view?.kind === "failed"}
      <div class="alert alert-danger" role="alert" data-testid="send-failed">
        <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        <div class="min-w-0 flex-1 text-fg">{$_("send_failed")}</div>
      </div>
    {:else if view?.kind === "done"}
      {@const { queued, alreadySynchronized, refused } = view.report}
      {#if queued > 0}
        <div class="alert {waiting ? 'alert-warn' : 'alert-success'}" data-testid="send-queued">
          {#if waiting}
            <Clock class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          {:else}
            <CircleCheck class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          {/if}
          <div class="min-w-0 flex-1 text-fg">
            {$_(waiting ? "send_waiting" : "send_queued", { values: { count: queued } })}
            {#if waiting}<span data-testid="send-waiting">{$_(waiting)}</span>{/if}
          </div>
        </div>
      {/if}
      {#if alreadySynchronized > 0}
        <p data-testid="send-already">{$_("send_already", { values: { count: alreadySynchronized } })}</p>
      {/if}
      {#if refused.length > 0}
        <div class="alert alert-danger" data-testid="send-refused">
          <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          <div class="min-w-0 flex-1 text-fg">
            <p class="font-medium">{$_("send_refused", { values: { count: refused.length } })}</p>
            <ul class="mt-2 max-h-[36vh] space-y-2 overflow-y-auto">
              {#each refused as { path, reason } (path)}
                <li>
                  <span class="block text-[0.83rem] font-medium break-words" title={path}>{fileName(path)}</span>
                  <span class="block text-[0.8rem] text-muted">
                    {$_(REFUSALS[reason.kind], { values: { instance: $_(instanceNameKey(view.session.account.kind)) } })}
                    {#if reason.kind === "unreadable"}<span class="block text-[0.75rem] break-words">{reason.message}</span>{/if}
                  </span>
                </li>
              {/each}
            </ul>
          </div>
        </div>
      {/if}
    {/if}
  </div>

  {#snippet footer()}
    {#if view?.kind === "choose"}
      <button class="btn btn-ghost" type="button" onclick={() => controller.close()}>{$_("send_cancel")}</button>
      <button bind:this={next} class="btn btn-primary" type="submit" form="send-form">{$_("send_confirm")}</button>
    {:else if view?.kind === "failed"}
      <button class="btn btn-ghost" type="button" onclick={() => controller.close()}>{$_("send_cancel")}</button>
      <button bind:this={next} class="btn btn-primary" type="button" onclick={() => controller.retry()}>{$_("send_retry")}</button>
    {:else}
      <button
        bind:this={next}
        class="btn btn-primary"
        type="button"
        disabled={view?.kind === "sending"}
        onclick={() => controller.close()}
      >
        {$_("send_ok")}
      </button>
    {/if}
  {/snippet}
</Modal>
