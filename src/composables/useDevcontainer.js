import { ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * The `.devcontainer/` a project could be opened with: previewed first, then
 * written on request.
 *
 * Lifted out of `DevcontainerPane.vue`.
 */
export function useDevcontainer(name) {
  const plan = ref(null);
  const { run, busy, error } = useAsyncAction();
  const written = ref(null);
  /** The path of the file shown expanded. */
  const open = ref('');

  const preview = () =>
    run(async () => {
      written.value = null;
      try {
        plan.value = await api.projectDevcontainerPlan(name.value);
        // The first file open, so the pane arrives showing something rather
        // than a list of names to press. `devcontainer.json` is the one a
        // reader looks for; it is also the shortest.
        open.value = plan.value.files.find((f) => f.path === 'devcontainer.json')?.path ?? '';
      } catch (e) {
        plan.value = null;
        throw e;
      }
    });

  const write = () =>
    run(async () => {
      written.value = asList(await api.projectDevcontainerWrite(name.value));
    });

  return { plan, busy, error, written, open, preview, write };
}
