<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import { _ } from "svelte-i18n";

  let { message, testid, class: className = "" }: { message: string; testid: string; class?: string } = $props();
</script>

<!-- The Account is still there as it was; `message` is the locale key that says why. -->
<div class="alert alert-danger {className}" role="alert" data-testid={testid}>
  <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
  <div class="min-w-0 flex-1 font-medium text-fg">{$_(message)}</div>
</div>
