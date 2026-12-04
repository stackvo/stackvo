import { ref } from 'vue';
import { api, asList } from '@/lib/ipc';

/**
 * The assistant rule files this app writes into one project.
 *
 * Only the `workspace` scope: the global rows are about the machine and are
 * Settings' question, not a project page's. Settings drives the same three
 * commands, so there is one implementation and two doors to it.
 *
 * Lifted out of `AgentPane.vue`.
 */
export function useAgentRules(name) {
  const rows = ref([]);
  const error = ref(null);
  const loading = ref(false);
  /** The id of the row being written or removed. */
  const busy = ref(null);

  async function load() {
    loading.value = true;
    error.value = null;
    try {
      rows.value = asList(await api.rulesStatus(name.value)).filter((r) => r.scope === 'workspace');
    } catch (e) {
      error.value = e;
    } finally {
      loading.value = false;
    }
  }

  /**
   * One write, then a re-read. On failure the re-read comes first and the
   * error after it: a failed write may still have changed the file, and a row
   * describing the old state would be a claim nobody checked. Not
   * `useAsyncAction`, because the re-read clears the same error line.
   */
  async function change(row, fn) {
    busy.value = row.id;
    error.value = null;
    try {
      await fn();
      await load();
    } catch (e) {
      await load();
      error.value = e;
    } finally {
      busy.value = null;
    }
  }

  const apply = (row) => change(row, () => api.rulesApply(row.id, 'workspace', name.value));
  const remove = (row) => change(row, () => api.rulesRemove(row.id, 'workspace', name.value));

  return { rows, error, loading, busy, load, apply, remove };
}
