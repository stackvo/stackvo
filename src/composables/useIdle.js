import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * Projects nobody has visited lately, and stopping them.
 *
 * Lifted out of `IdlePane` so the pane owns markup and nothing else. Per call:
 * one pane reads it. The threshold itself is a `.env` key and stays with the
 * shared env editor.
 */
export function useIdle() {
  const rows = ref([]);
  const { run, busy, error } = useAsyncAction();

  const suspendable = computed(() => rows.value.filter((row) => row.suspendable));

  async function load() {
    error.value = null;
    try {
      rows.value = asList(await api.projectsIdle());
    } catch (e) {
      error.value = e;
    }
  }

  const suspend = () =>
    run(async () => {
      const stopped = asList(await api.projectsSuspendIdle());
      // Named, not counted: this is a background-shaped action and its whole
      // risk is being surprising.
      rows.value = rows.value.filter((row) => !stopped.includes(row.project));
    });

  return { rows, error, busy, suspendable, load, suspend };
}
