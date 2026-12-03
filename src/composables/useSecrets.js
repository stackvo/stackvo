import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';
import { useInventoryStore } from '@/stores/inventory';

/**
 * Where each credential lives, and the scan for ones that leaked into git.
 *
 * Lifted out of `SecretsPane` so the pane owns markup and nothing else. Per
 * call: one pane reads it. The project picker lists the inventory store's
 * projects, loaded here only if nothing has loaded them yet.
 */

/**
 * Model providers' keys. Not a severity — what these share is a second
 * question: an application that sends every request to an outside model is one
 * where "which of my containers can reach the internet" stops being
 * theoretical.
 */
const MODEL_PROVIDER_RULES = ['openaiKey', 'googleApiKey', 'anthropicKey'];

export function useSecrets() {
  const inventory = useInventoryStore();

  /** @type {import('vue').Ref<any>} — `secrets_status` is untyped on the boundary. */
  const status = ref({ available: false, keys: [] });
  const loading = ref(false);
  /** `busy` is the key being moved or restored. */
  const { run, busyKey: busy, error } = useAsyncAction();

  const scan = ref(null);
  const scanning = ref(false);
  const scanError = ref(null);
  /** `null` scans only this machine's `.env`; a project adds its repository. */
  const project = ref(null);
  const projects = computed(() => inventory.projects.map((p) => p.name));

  const modelKeyFound = computed(() =>
    (scan.value?.findings ?? []).some((finding) => MODEL_PROVIDER_RULES.includes(finding.rule))
  );

  async function findLeaks() {
    scanning.value = true;
    scanError.value = null;
    try {
      scan.value = await api.leaksScan(project.value ?? undefined);
    } catch (e) {
      scan.value = null;
      scanError.value = e;
    } finally {
      scanning.value = false;
    }
  }

  const untracking = ref(false);
  const untracked = ref(null);

  async function untrackEnv() {
    untracking.value = true;
    scanError.value = null;
    try {
      untracked.value = await api.envUntrack(project.value);
      // Re-read, so the finding that prompted this stops being on screen once
      // it is no longer true.
      scan.value = await api.leaksScan(project.value ?? undefined);
    } catch (e) {
      untracked.value = null;
      scanError.value = e;
    } finally {
      untracking.value = false;
    }
  }

  const moved = computed(() => status.value.keys.filter((k) => k.moved));
  const broken = computed(() => moved.value.filter((k) => !k.resolvable));

  /** Keys with no value are not offered: there is nothing to move. */
  const rows = computed(() => status.value.keys.filter((k) => k.set));

  async function load() {
    loading.value = true;
    error.value = null;
    try {
      status.value = await api.secretsStatus();
      // Not fatal: a machine with no workspace still has a keystore and a list.
      // The store catches its own failure and answers with no projects.
      if (!inventory.projects.length) await inventory.loadProjects();
    } catch (e) {
      error.value = e;
    } finally {
      loading.value = false;
    }
  }

  /**
   * Re-read first, then report. A failed move may still have written the
   * keystore entry, so a row showing the old state would be a claim about the
   * disk that nobody checked — but `load()` clears `error` on the way in, so
   * setting it before the re-read wipes the only thing that told the user
   * anything happened. `run` sets it after the `finally`.
   */
  function toggle(row) {
    return run(async () => {
      try {
        if (row.moved) await api.secretRestore(row.key);
        else await api.secretMove(row.key);
      } finally {
        await load();
      }
    }, row.key);
  }

  return {
    status,
    error,
    busy,
    loading,
    scan,
    scanning,
    scanError,
    project,
    projects,
    modelKeyFound,
    untracking,
    untracked,
    moved,
    broken,
    rows,
    findLeaks,
    untrackEnv,
    load,
    toggle,
  };
}
