<script lang="ts">
  import type { Snippet } from "svelte";
  import { _ } from "svelte-i18n";
  import type { WatchedFoldersController } from "./watched-folders-controller.svelte";

  let {
    controller,
    instance,
    autofocus = false,
    disabled = false,
    children,
  }: {
    controller: WatchedFoldersController;
    /** The product name of the Instance, e.g. "Paperless-ngx". */
    instance: string;
    /** The field gets the focus when its dialog opens. */
    autofocus?: boolean;
    disabled?: boolean;
    /** A button beside the field. */
    children?: Snippet;
  } = $props();

  const problem = $derived(controller.tagProblemMessage);
</script>

<!-- The tag of a Watched Folder, in the add dialog and in the folder's settings. -->
<div class="flex gap-2">
  <input
    id="folder-tag"
    class="input h-9 min-w-0 flex-1 text-[0.8rem]"
    type="text"
    maxlength="128"
    autocomplete="off"
    spellcheck="false"
    aria-describedby="folder-tag-hint"
    aria-invalid={problem !== null}
    data-autofocus={autofocus || undefined}
    {disabled}
    bind:value={controller.tagDraft}
  />
  {@render children?.()}
</div>
{#if problem}
  <p class="mt-2 text-[0.8rem] font-medium break-words text-danger" role="alert" data-testid="folder-tag-problem">
    {$_(problem.key, { values: problem.values })}
  </p>
{/if}
<p class="hint" id="folder-tag-hint">{$_("folder_tag_hint", { values: { instance } })}</p>
