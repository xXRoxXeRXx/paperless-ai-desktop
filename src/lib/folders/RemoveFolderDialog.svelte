<script lang="ts">
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import { _ } from "svelte-i18n";
  import type { WatchedFolder } from "../tauri/desktop-adapter";
  import Modal from "../ui/Modal.svelte";

  let {
    folder,
    instance,
    busy,
    onConfirm,
    onCancel,
  }: {
    folder: WatchedFolder;
    /** The product name of the Instance, e.g. "Paperless-ngx". */
    instance: string;
    busy: boolean;
    onConfirm: () => void;
    onCancel: () => void;
  } = $props();
</script>

<Modal role="alertdialog" {busy} {onCancel} describedBy="remove-folder-text" testid="remove-folder-dialog">
  {#snippet title()}{$_("folders_remove_title")}{/snippet}
  <p class="mt-2 font-mono text-[0.8rem] break-all text-fg">{folder.path}</p>
  <p id="remove-folder-text" class="mt-3 text-sm leading-relaxed text-muted">{$_("folders_remove_text", { values: { instance } })}</p>
  {#snippet footer()}
    <!-- Keeping the folder is the safe answer, so it has the focus. -->
    <button class="btn btn-ghost" type="button" disabled={busy} data-autofocus onclick={onCancel}>
      {$_("folders_remove_cancel")}
    </button>
    <button class="btn btn-danger" type="button" disabled={busy} onclick={onConfirm}>
      {#if busy}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
      {$_("folders_remove_confirm")}
    </button>
  {/snippet}
</Modal>
