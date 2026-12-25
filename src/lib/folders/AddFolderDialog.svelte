<script lang="ts">
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import { _ } from "svelte-i18n";
  import Modal from "../ui/Modal.svelte";
  import FolderTagField from "./FolderTagField.svelte";
  import type { WatchedFoldersController } from "./watched-folders-controller.svelte";

  let {
    controller,
    path,
    instance,
  }: {
    controller: WatchedFoldersController;
    /** The picked folder. */
    path: string;
    /** The product name of the Instance, e.g. "Paperless-ngx". */
    instance: string;
  } = $props();

  const formId = $props.id();
</script>

<!-- The settings of a picked folder before it becomes a Watched Folder and its first uploads start. -->
<Modal size="md" busy={controller.adding} onCancel={() => controller.cancelAdd()} testid="add-folder-dialog">
  {#snippet title()}{$_("folders_add")}{/snippet}
  {#snippet subtitle()}<p class="mt-1 text-[0.8rem] break-all text-muted">{path}</p>{/snippet}
  <form
    id={formId}
    class="mt-4"
    onsubmit={(event) => {
      event.preventDefault();
      void controller.confirmAdd();
    }}
  >
    <label class="label" for="folder-tag">{$_("folder_tag_label")}</label>
    <FolderTagField {controller} {instance} autofocus disabled={controller.adding} />
  </form>
  {#snippet footer()}
    <button class="btn btn-ghost" type="button" disabled={controller.adding} onclick={() => controller.cancelAdd()}>
      {$_("folders_remove_cancel")}
    </button>
    <button class="btn btn-primary" type="submit" form={formId} disabled={controller.adding}>
      {#if controller.adding}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
      {$_("folders_add")}
    </button>
  {/snippet}
</Modal>
