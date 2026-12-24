<script lang="ts">
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import { _ } from "svelte-i18n";
  import { instanceNameKey } from "../instance/instance-name";
  import type { InstanceKind, SharedFolder } from "../tauri/desktop-adapter";
  import Modal from "../ui/Modal.svelte";

  let {
    shared,
    instanceKind,
    confirmLabel,
    busy,
    onConfirm,
    onCancel,
  }: {
    shared: SharedFolder[];
    instanceKind: InstanceKind;
    /** The button that adds the folders anyway. */
    confirmLabel: string;
    busy: boolean;
    onConfirm: () => void;
    onCancel: () => void;
  } = $props();

  const instance = $derived($_(instanceNameKey(instanceKind)));
  // A Built-in Archive compares files only within a Library, and a user can open every Document of
  // the Library their uploads go to. Paperless-ngx compares with all Documents, whoever owns them.
  const effect = $derived(instanceKind === "paperlessNgx" ? "shared_folders_effect_ngx" : "shared_folders_effect_ai");
</script>

<!-- Folders another Account of the same Instance watches, too: allowed, once the user knows. -->
<Modal role="alertdialog" size="md" {busy} {onCancel} describedBy="shared-folders-text" testid="shared-folders-dialog">
  {#snippet title()}{$_("shared_folders_title")}{/snippet}
  <div id="shared-folders-text" class="mt-2 space-y-3 text-sm leading-relaxed text-muted">
    <p>{$_("shared_folders_text", { values: { instance } })}</p>
    <ul class="max-h-[35vh] space-y-2 overflow-y-auto">
      {#each shared as { path, accountName, existingPath }, index (index)}
        <li data-testid="shared-folder">
          <span class="block font-mono text-[0.8rem] break-all text-fg">{path}</span>
          <span class="block text-[0.8rem] break-words">
            {path === existingPath
              ? $_("shared_folders_same", { values: { name: accountName } })
              : $_("shared_folders_overlap", { values: { name: accountName, path: existingPath } })}
          </span>
        </li>
      {/each}
    </ul>
    <p>{$_(effect)}</p>
  </div>
  {#snippet footer()}
    <!-- The safe answer has the focus. -->
    <button class="btn btn-ghost" type="button" disabled={busy} data-autofocus onclick={onCancel}>
      {$_("shared_folders_cancel")}
    </button>
    <button class="btn btn-primary" type="button" disabled={busy} onclick={onConfirm}>
      {#if busy}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
      {confirmLabel}
    </button>
  {/snippet}
</Modal>
