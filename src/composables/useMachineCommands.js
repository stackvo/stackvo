import { ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * What `<root>/commands.json` holds: where the file goes, what it found, and
 * what it refused.
 *
 * Lifted out of `MachineCommandsPane` so the pane owns markup and nothing else.
 * Read-only, as the pane is: the file is the interface.
 */
export function useMachineCommands() {
  const state = ref(null);
  const loading = ref(true);

  async function load() {
    loading.value = true;
    try {
      // Best effort: a workspace that cannot be read is an empty pane with its
      // path line still showing, not a page that refuses to open.
      state.value = await api.machineCommands().catch(() => null);
    } finally {
      loading.value = false;
    }
  }

  return { state, loading, load };
}
