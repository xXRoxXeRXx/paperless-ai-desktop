<script lang="ts">
  import LogOut from "lucide-svelte/icons/log-out";
  import { _ } from "svelte-i18n";
  import Modal from "../ui/Modal.svelte";

  let { onConfirm, onCancel }: { onConfirm: () => void; onCancel: () => void } = $props();
</script>

<!-- Signing out of a Paperless-ngx Instance: its API Token stays valid, because Paperless-ngx has no API to revoke it. -->
<Modal role="alertdialog" {onCancel} describedBy="sign-out-text" testid="sign-out-dialog">
  {#snippet title()}{$_("sign_out_ngx_title")}{/snippet}
  <p id="sign-out-text" class="mt-2 text-sm leading-relaxed text-muted">{$_("sign_out_ngx_text")}</p>
  {#snippet footer()}
    <!-- The safe answer has the focus. -->
    <button class="btn btn-ghost" type="button" data-autofocus onclick={onCancel}>
      {$_("sign_out_ngx_cancel")}
    </button>
    <button class="btn btn-primary" type="button" onclick={onConfirm}>
      <LogOut class="size-4" aria-hidden="true" />
      {$_("main_sign_out")}
    </button>
  {/snippet}
</Modal>
