<script lang="ts">
  import LoaderCircle from "lucide-svelte/icons/loader-circle";
  import Plus from "lucide-svelte/icons/plus";
  import X from "lucide-svelte/icons/x";
  import { _ } from "svelte-i18n";
  import type { WatchedFolder } from "../tauri/desktop-adapter";
  import Modal from "../ui/Modal.svelte";
  import FolderTagField from "./FolderTagField.svelte";
  import type { WatchedFoldersController } from "./watched-folders-controller.svelte";

  let {
    controller,
    folder,
    instance,
  }: {
    controller: WatchedFoldersController;
    folder: WatchedFolder;
    /** The product name of the Instance, e.g. "Paperless-ngx". */
    instance: string;
  } = $props();

  const busy = $derived(controller.savingPatterns || controller.savingTag);
</script>

<!-- The settings of one Watched Folder: its tag and its Exclusion Patterns. Each change is saved on its own. -->
<Modal size="md" {busy} onCancel={() => controller.closeSettings()} testid="folder-settings-dialog">
  {#snippet title()}{$_("folder_settings_title")}{/snippet}
  {#snippet subtitle()}<p class="mt-1 text-[0.8rem] break-all text-muted">{folder.path}</p>{/snippet}
  <form
    class="mt-4"
    onsubmit={(event) => {
      event.preventDefault();
      void controller.saveTag();
    }}
  >
    <h3 class="mb-2 text-[0.83rem] font-semibold text-fg"><label for="folder-tag">{$_("folder_tag_label")}</label></h3>
    <FolderTagField {controller} {instance}>
      <button class="btn btn-secondary" type="submit" disabled={controller.savingTag || !controller.tagChanged}>
        {#if controller.savingTag}<LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{/if}
        {$_("folder_tag_save")}
      </button>
    </FolderTagField>
  </form>
  <h3 class="mt-5 text-[0.83rem] font-semibold text-fg">{$_("exclusions_title")}</h3>
  {#if folder.exclusionPatterns.length === 0}
    <p class="mt-1 text-[0.8rem] text-muted" data-testid="exclusions-none">{$_("exclusions_none")}</p>
  {:else}
    <ul class="mt-2 flex flex-wrap gap-1.5">
      {#each folder.exclusionPatterns as pattern (pattern)}
        <li
          class="inline-flex max-w-full items-center gap-1 rounded-md border border-border bg-surface-2 py-0.5 pr-0.5 pl-2 text-[0.78rem] text-fg"
          data-testid="exclusion-pattern"
        >
          <span class="min-w-0 break-all">{pattern}</span>
          <button
            class="shrink-0 rounded p-0.5 text-muted hover:bg-surface-3/70 hover:text-fg disabled:opacity-50"
            type="button"
            disabled={controller.savingPatterns}
            aria-label={$_("exclusions_remove_label", { values: { pattern } })}
            onclick={() => controller.removePattern(pattern)}
          >
            <X class="size-3.5" aria-hidden="true" />
          </button>
        </li>
      {/each}
    </ul>
  {/if}
  <form
    class="mt-3 flex gap-2"
    onsubmit={(event) => {
      event.preventDefault();
      void controller.addPattern();
    }}
  >
    <label class="sr-only" for="exclusion-input">{$_("exclusions_input_label")}</label>
    <input
      id="exclusion-input"
      class="input h-9 min-w-0 flex-1 text-[0.8rem]"
      type="text"
      placeholder="*.draft.pdf"
      autocapitalize="off"
      autocomplete="off"
      spellcheck="false"
      aria-describedby="exclusion-hint"
      data-autofocus
      bind:value={controller.patternDraft}
    />
    <button
      class="btn btn-secondary"
      type="submit"
      disabled={controller.savingPatterns || controller.patternDraft.trim() === ""}
    >
      {#if controller.savingPatterns}
        <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
      {:else}
        <Plus class="size-4" aria-hidden="true" />
      {/if}
      {$_("exclusions_add")}
    </button>
  </form>
  {#if controller.patternProblemMessage}
    {@const message = controller.patternProblemMessage}
    <p class="mt-2 text-[0.8rem] font-medium break-words text-danger" role="alert" data-testid="exclusions-problem">
      {$_(message.key, { values: message.values })}
    </p>
  {/if}
  <p class="hint" id="exclusion-hint">{$_("exclusions_hint", { values: { instance } })}</p>
  {#snippet footer()}
    <button
      class="btn btn-secondary"
      type="button"
      disabled={busy}
      onclick={() => controller.closeSettings()}
    >
      {$_("folder_settings_close")}
    </button>
  {/snippet}
</Modal>
