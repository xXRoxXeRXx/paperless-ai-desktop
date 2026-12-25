<script lang="ts" module>
  import CircleAlert from "lucide-svelte/icons/circle-alert";
  import CircleCheck from "lucide-svelte/icons/circle-check";
  import CircleDashed from "lucide-svelte/icons/circle-dashed";
  import CirclePause from "lucide-svelte/icons/circle-pause";
  import CloudOff from "lucide-svelte/icons/cloud-off";
  import FileClock from "lucide-svelte/icons/file-clock";
  import FileKey from "lucide-svelte/icons/file-key";
  import FileX from "lucide-svelte/icons/file-x";
  import KeyRound from "lucide-svelte/icons/key-round";
  import RefreshCw from "lucide-svelte/icons/refresh-cw";
  import Shield from "lucide-svelte/icons/shield";
  import ShieldAlert from "lucide-svelte/icons/shield-alert";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import Unplug from "lucide-svelte/icons/unplug";
  import type { AccountStatusKind } from "./account-session.svelte";

  /** Every state has its own shape, so the colour is never the only difference. */
  export const ACCOUNT_STATUS: Record<AccountStatusKind, { icon: typeof CircleCheck; tone: string; label: string }> = {
    loading: { icon: CircleDashed, tone: "text-faint", label: "status_loading" },
    synchronized: { icon: CircleCheck, tone: "text-success", label: "status_synchronized" },
    synchronizing: { icon: RefreshCw, tone: "animate-spin text-info", label: "status_synchronizing" },
    paused: { icon: CirclePause, tone: "text-warn", label: "status_paused" },
    offline: { icon: CloudOff, tone: "text-warn", label: "status_offline" },
    httpRefused: { icon: ShieldAlert, tone: "text-warn", label: "status_http_refused" },
    proxyRefused: { icon: Shield, tone: "text-warn", label: "status_proxy_refused" },
    clientCertificateMissing: { icon: FileKey, tone: "text-warn", label: "status_certificate_missing" },
    clientCertificateRefused: { icon: FileX, tone: "text-warn", label: "status_certificate_refused" },
    clientCertificateExpired: { icon: FileClock, tone: "text-warn", label: "status_certificate_expired" },
    signInRequired: { icon: KeyRound, tone: "text-danger", label: "status_sign_in_required" },
    companionMode: { icon: Unplug, tone: "text-warn", label: "status_companion_mode" },
    problems: { icon: TriangleAlert, tone: "text-danger", label: "status_problems" },
    unavailable: { icon: CircleAlert, tone: "text-danger", label: "account_unavailable_title" },
  };
</script>

<script lang="ts">
  let { status }: { status: AccountStatusKind } = $props();

  const view = $derived(ACCOUNT_STATUS[status]);
</script>

<!-- The status symbol of an Account; its text is up to the caller (`ACCOUNT_STATUS[status].label`). -->
<view.icon class="size-4 shrink-0 {view.tone}" aria-hidden="true" data-testid="account-status-icon" data-status={status} />
