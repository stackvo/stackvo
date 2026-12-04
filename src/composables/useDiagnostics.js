import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * What to send when something is wrong, and what this machine looks like.
 *
 * Lifted out of `DiagnosticsPane` so the pane owns markup and nothing else.
 * Per call: one pane reads it. The file dialogs stay in the pane — a
 * composable that imports a Tauri plugin cannot be exercised without one — so
 * the archive and the comparison take the path the person chose.
 */

/** Ordered by what somebody has to do about a clause, not by name. */
const ORDER = { bypassed: 0, unmeasured: 1, holding: 2, silent: 3 };

export function useDiagnostics() {
  const logs = ref(null);
  /**
   * The images this app runs and did not build.
   *
   * `pkg::MOVING_TAGS` forbids `latest` for a third-party package — *"an image
   * that changes under a fixed manifest has no digest the manifest can pin"* —
   * and six of these ship on it. So the rule applied to everybody except this
   * application, and the day a broken `cloudflared:latest` is published every
   * user's tunnels stop at once with no version to go back to.
   *
   * Shown here because "what will this machine pull, and from where" is a fact
   * about the machine, which is what this pane is. Shown to everyone rather than
   * only on a managed machine: the moving tag is true either way, and the person
   * whose tunnels break is not usually the one with a policy file.
   */
  const images = ref([]);
  const moving = computed(() => images.value.filter((i) => i.moving));
  /**
   * Is any of the administrator's policy actually in force on this machine?
   *
   * `policyStatus` above answers what the file says. This answers whether it
   * holds here, and most of what it finds is not somebody breaking a rule — it is
   * a rule that arrived on a machine that was already set up and still has work
   * to do: a project generated before the registry mirror, a package installed
   * before the list that would have refused it, an index cached before the
   * signature became mandatory.
   *
   * Rendered only on a managed machine. On every other one the honest report is
   * "there is no policy", which the pane above already says by not appearing.
   *
   * The states are ordered by what somebody has to do about them, not by name:
   * bypassed is work, unmeasured is a question, silent is nothing at all.
   */
  const compliance = ref(null);

  const clauses = computed(() =>
    [...(compliance.value?.clauses ?? [])].sort(
      (a, b) => (ORDER[a.state] ?? 9) - (ORDER[b.state] ?? 9)
    )
  );

  async function load() {
    logs.value = await api.logsInfo().catch(() => null);
    const policy = await api.policyStatus().catch(() => null);
    images.value = Array.isArray(policy?.images) ? policy.images : [];
    // Only on a managed machine, and only after the status call has said so —
    // one round trip rather than two on the overwhelming majority of machines.
    if (policy?.active) compliance.value = await api.policyCompliance().catch(() => null);
  }

  // The diagnostic archive. `bundle` holds the last result so the pane can name
  // what went in.
  const bundle = ref(null);
  const { run: runBundle, busy: bundling, error: bundleError } = useAsyncAction();

  /** @param {string} path where the save dialog said to write it. */
  const saveBundle = (path) =>
    runBundle(async () => {
      bundle.value = await api.diagnosticsBundle(path);
    });

  // Somebody else's machine, held against this one.
  const comparison = ref(null);
  const { run: runCompare, busy: comparing, error: comparisonError } = useAsyncAction();

  /** @param {string} path the bundle or `environment.json` somebody sent. */
  const compare = (path) =>
    runCompare(async () => {
      comparison.value = await api.diagnosticsCompare(path);
    });

  /**
   * What can leave this machine, as far as Docker can say.
   *
   * Beside the images card because the two are halves of one question: that one
   * answers what this machine *pulls* and from where, and this answers what its
   * containers *can reach* — and, for anybody who set a registry mirror, which
   * containers did not come through it.
   *
   * Asked rather than loaded with the pane. It inspects every container and reads
   * a stats sample per running one; cheap when somebody presses a button, rude on
   * a timer.
   */
  const egress = ref(null);
  const { run: runEgress, busy: egressing, error: egressError } = useAsyncAction();

  const loadEgress = () =>
    runEgress(async () => {
      try {
        egress.value = await api.egressReport();
      } catch (e) {
        egress.value = null;
        throw e;
      }
    });

  return {
    logs,
    images,
    moving,
    compliance,
    clauses,
    load,
    bundle,
    bundling,
    bundleError,
    saveBundle,
    comparison,
    comparing,
    comparisonError,
    compare,
    egress,
    egressing,
    egressError,
    loadEgress,
  };
}
