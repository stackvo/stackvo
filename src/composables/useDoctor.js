import { ref } from 'vue';
import { api } from '@/lib/ipc';
import { useAppStore } from '@/stores/app';

/**
 * The doctor's report and every repair it offers, for `DoctorPanel`.
 *
 * The repairs deliberately reuse the existing flows rather than shortcut them:
 * hosts go through the reviewed-diff dialog (the panel's), never a blind
 * write; pruning volumes is opt-in behind its own warning. Each repair re-reads
 * the report when it lands, so the row it fixed goes green in place.
 */
export function useDoctor() {
  const app = useAppStore();

  const report = ref(null);
  const error = ref(null);
  const loading = ref(false);
  /** Which repair is running — keys the one spinner that should spin. */
  const busy = ref(null);

  /**
   * Per-member disk attribution, loaded with the report.
   *
   * Separate call and separate state: the sizes come from `list_containers`
   * with size=true, which the engine computes on demand and can take seconds
   * on a large stack — the rest of the report should not wait for it.
   */
  const owners = ref(null);

  /** The last prune's outcome, shown until the next action. */
  const pruneResult = ref(null);

  async function load() {
    loading.value = true;
    error.value = null;
    try {
      report.value = await api.doctor();
    } catch (e) {
      error.value = e;
    } finally {
      loading.value = false;
    }
    // After the report, not alongside it — and silently: with the engine down
    // the report already says so, and this list is simply absent.
    try {
      owners.value = report.value?.space ? await api.dockerDiskUsage() : null;
    } catch {
      owners.value = null;
    }
  }

  /**
   * One repair: mark it busy, run it, re-read the report. `fn` answering a
   * report replaces it instead of re-reading.
   *
   * @param {string} key
   * @param {() => Promise<any>} fn
   * @returns {Promise<boolean>} whether it went through.
   */
  async function repair(key, fn) {
    busy.value = key;
    error.value = null;
    try {
      await fn();
      return true;
    } catch (e) {
      error.value = e;
      return false;
    } finally {
      busy.value = null;
    }
  }

  /** Route a requirement's repair through the store — it already knows that
   *  `workspace` means the folder picker and `engine` means start-and-poll. */
  async function fixRequirement(id) {
    busy.value = id;
    try {
      await app.fixRequirement(id);
      await load();
    } finally {
      busy.value = null;
    }
  }

  /**
   * Take one unbuildable extension out of one selection. The command answers
   * with the new report.
   */
  const dropExtension = (row) =>
    repair(`ext-${row.subject}-${row.extension}`, async () => {
      report.value = await api.doctorDropExtension(row.subject, row.extension);
    });

  /**
   * Bring the core containers up — the same `minimal` mode the first-run setup
   * uses, which is the `core` profile and nothing else. Not `all`: the finding
   * is "the proxy is not running", and answering it by starting every enabled
   * service would be a repair larger than the problem.
   */
  const startCore = () =>
    repair('core', async () => {
      await api.composeUp('minimal', []);
      await load();
    });

  const regenerate = () =>
    repair('generated', async () => {
      await api.generateRun('all');
      await load();
    });

  /**
   * @param {{ images: boolean, volumes: boolean, buildCache: boolean }} what
   * @param {() => void} [onPruned] runs once the prune lands, before the re-read.
   * @returns {Promise<boolean>} whether it went through.
   */
  const prune = ({ images, volumes, buildCache }, onPruned = () => {}) =>
    repair('prune', async () => {
      pruneResult.value = await api.dockerPrune(images, volumes, buildCache ? 'all' : 'keep');
      onPruned();
      await load();
    });

  return {
    report,
    owners,
    error,
    loading,
    busy,
    pruneResult,
    load,
    fixRequirement,
    dropExtension,
    startCore,
    regenerate,
    prune,
  };
}
