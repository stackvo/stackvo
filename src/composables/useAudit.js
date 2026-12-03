import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * The audit trail, and putting one act back.
 *
 * Lifted out of `AuditPane` so the pane owns markup and nothing else. Per call:
 * one pane reads it.
 */
export function useAudit() {
  const trail = ref(null);
  const loading = ref(true);
  /** `busyKey` is the `at` of the line being put back — one at a time. */
  const { run, busyKey: undoing, error } = useAsyncAction();

  async function load() {
    loading.value = true;
    error.value = null;
    try {
      trail.value = await api.auditTrail();
    } catch (e) {
      error.value = e;
    } finally {
      loading.value = false;
    }
  }

  /**
   * Put one act back, then re-read.
   *
   * Re-read whichever way it went, and *before* the error is shown — the same
   * order the agents composable settled on for the same reason: a
   * partly-completed undo changed the machine, so a screen still showing the
   * old state would be a claim nobody checked. `load()` clears the error on its
   * way in, so `run` sets it after the `finally`.
   */
  function undo(entry) {
    return run(async () => {
      try {
        await api.auditUndo(entry.at);
      } finally {
        await load();
      }
    }, entry.at);
  }

  const entries = computed(() => trail.value?.entries ?? []);

  // `total` is every line in the file; `entries` is the capped tail. A screen
  // showing fifty of nine thousand has to say so or it reads as the history.
  const truncated = computed(() => (trail.value?.total ?? 0) > entries.value.length);

  return { trail, entries, truncated, error, loading, undoing, load, undo };
}
