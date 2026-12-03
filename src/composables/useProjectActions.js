import { ref } from 'vue';
import { api } from '@/lib/ipc';
import { useOperationsStore } from '@/stores/operations';

/**
 * Acting on a project from wherever its buttons are: the shell, the list, the
 * detail page, a remedy.
 *
 * Each of those had its own copy of the same few lines, and its own error ref.
 * The ref is still the caller's — pass the one its page already shows — so
 * every refusal lands where it did before.
 *
 * @param {import('vue').Ref<any>} [error]
 */
export function useProjectActions(error = ref(null)) {
  const ops = useOperationsStore();

  /**
   * Run `fn(name)` with the project marked busy.
   *
   * On success the flag is left for the operation's finished event to clear,
   * which keeps the row honest when something else acts on the project. That
   * needs `fn` to report under the project's own name; a command that reports
   * under something else passes `settle`, and the flag is cleared here once
   * `fn` (and `after`) have settled.
   *
   * A refusal clears it: nothing began, so no finished event is coming.
   *
   * @param {string} name
   * @param {(name: string) => any} fn
   * @param {{ after?: () => any, settle?: boolean }} [options]
   *   `after` runs inside the same try, so its failure is reported too.
   * @returns {Promise<boolean>} whether it went through.
   */
  async function act(name, fn, { after, settle = false } = {}) {
    error.value = null;
    ops.markBusy(name, true);
    try {
      await fn(name);
      await after?.();
      return true;
    } catch (e) {
      error.value = e;
      if (!settle) ops.markBusy(name, false);
      return false;
    } finally {
      if (settle) ops.markBusy(name, false);
    }
  }

  /** The terminal chosen in Settings, on this project's container. */
  async function openTerminal(project) {
    error.value = null;
    // `PtyTarget` is a oneOf, which the type generator renders as an opaque record.
    const target = /** @type {any} */ ({ kind: 'container', name: project.containerName });
    try {
      await api.terminalOpenExternal(target);
    } catch (e) {
      error.value = e;
    }
  }

  /**
   * The two remedies a pane offers for a container that does not match its
   * manifest, as `fn`s for `act`: rebuild the image, or recreate the container
   * from the image it already has.
   */
  const build = (name) => api.projectBuild(name);
  const recreate = (name) => api.composeUpProject(name);

  return { act, openTerminal, build, recreate, error };
}
