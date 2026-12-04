import { ref, unref } from 'vue';
import { api, asList } from '@/lib/ipc';

/**
 * The commands you run in a project every day.
 *
 * Only the id crosses the boundary; the argv is built on the Rust side from a
 * fixed catalog, so nothing here can name a program to execute.
 *
 * Interactive commands open the user's own terminal and resolve to null —
 * there is nothing to stream, and an in-app REPL beside the terminal they have
 * already configured would be the worse of the two.
 *
 * @param {import('vue').MaybeRef<string>} name
 * @param {import('vue').Ref<any>} [error] the page's error line.
 */
export function useQuickCommands(name, error = ref(null)) {
  const commands = ref([]);
  /** The id of the command running, or ''. */
  const busy = ref('');

  async function load() {
    try {
      commands.value = asList(await api.quickCommands(unref(name)));
    } catch {
      // A project with none of the marker files is the common case, not a fault.
      commands.value = [];
    }
  }

  async function run(command) {
    busy.value = command.id;
    error.value = null;
    try {
      await api.quickCommandRun(unref(name), command.id);
    } catch (e) {
      error.value = e;
    } finally {
      busy.value = '';
    }
  }

  return { commands, busy, load, run };
}
