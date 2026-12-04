import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * Opening the project's running container in an editor: VS Code attaches to
 * it, PhpStorm is pointed at a dev-container file StackVo writes.
 *
 * Lifted out of `EditorPane.vue`.
 */
export function useEditor(name) {
  const status = ref(null);
  const { run, busy, error } = useAsyncAction();

  const readiness = computed(() => status.value?.readiness ?? null);
  /**
   * The other editor, which needs a file rather than an address.
   *
   * PhpStorm has no attach-to-a-running-container connection type. What it has
   * is Dev Containers, and a dev container that names StackVo's own compose
   * files and this project's service is not a second container — it is the
   * one already running. So this half is a file StackVo writes and a path the
   * user points the IDE at.
   */
  const jetbrains = computed(() => status.value?.jetbrains ?? null);
  /** One reason, not a list: the first is the one to act on. */
  const blocker = computed(() => readiness.value?.blockers?.[0] ?? null);
  const caveats = computed(() => readiness.value?.caveats ?? []);
  const attachable = computed(() => Boolean(readiness.value?.attachable));
  const installed = computed(() => Boolean(status.value?.editorInstalled));

  /**
   * Re-read the container.
   *
   * `keepError` is what stops the re-read from swallowing the refusal that
   * caused it. Pressing the button and being told no ends in a fresh read — the
   * container is not what the pane thought it was — and a plain "clear the
   * error first" would blank the sentence explaining why, half a frame after it
   * appeared.
   */
  async function load({ keepError = false } = {}) {
    try {
      status.value = await api.editorStatus(name.value);
      if (!keepError) error.value = null;
    } catch (e) {
      // Not fatal to the page: this pane is one button, and a project whose
      // container cannot be read is a state the rest of the tab already shows.
      status.value = null;
      error.value = e;
    }
  }

  /**
   * Run one action, then re-read either way. A refusal means the container
   * changed under the render, and the pane should now be showing what it
   * changed to — with the refusal still on screen, which is what `keepError`
   * is for.
   */
  async function act(fn) {
    await run(fn);
    await load({ keepError: Boolean(error.value) });
  }

  const attach = () => act(() => api.editorAttach(name.value));

  /** Write (or refresh) the file PhpStorm is pointed at. */
  const writeJetbrains = () => act(() => api.editorJetbrainsWrite(name.value));

  return {
    status,
    busy,
    error,
    readiness,
    jetbrains,
    blocker,
    caveats,
    attachable,
    installed,
    load,
    attach,
    writeJetbrains,
  };
}
