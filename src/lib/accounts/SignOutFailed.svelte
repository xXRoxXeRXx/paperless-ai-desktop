<script lang="ts">
  import CircleX from "lucide-svelte/icons/circle-x";
  import { _ } from "svelte-i18n";

  let { class: className = "" }: { class?: string } = $props();
</script>

<!-- The Account is still signed in, because its credentials could not be removed from the keyring. -->
<div class="alert alert-danger {className}" role="alert" data-testid="sign-out-failed">
  <CircleX class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
  <div class="min-w-0 flex-1 font-medium text-fg">{$_("sign_out_failed")}</div>
</div>
