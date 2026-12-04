import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';
import { useDbTargets } from '@/composables/useDbTargets';

/**
 * One database server's statement log: switched on, read back, and cleared.
 *
 * The databases are asked for here rather than passed in. `db_targets` is a
 * workspace-level answer — which database services exist and whether they are
 * running — and threading it through the page would make this pane's
 * correctness depend on a parent remembering to fetch it.
 *
 * Lifted out of `QueryLogPane.vue`.
 */
export function useQueryLog() {
  const { usable, load: readTargets } = useDbTargets();

  const service = ref(null);
  const session = ref(null);
  const { run, busy, error } = useAsyncAction();

  const recording = computed(() => session.value?.recording === true);
  const repeats = computed(() => asList(session.value?.repeats));
  const entries = computed(() => asList(session.value?.entries));

  async function load() {
    if (!service.value) return;
    error.value = null;
    try {
      session.value = await api.queryLog(service.value);
    } catch (e) {
      error.value = e;
    }
  }

  async function loadTargets() {
    try {
      await readTargets();
    } catch (e) {
      error.value = e;
    }
  }

  const toggle = (on) =>
    run(async () => {
      session.value = await api.queryLogRecord(service.value, on);
    });

  const clear = () =>
    run(async () => {
      session.value = await api.queryLogClear(service.value);
    });

  return {
    usable,
    service,
    session,
    busy,
    error,
    recording,
    repeats,
    entries,
    load,
    loadTargets,
    toggle,
    clear,
  };
}
