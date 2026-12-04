import { ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * The extra containers a project declared in its own `stackvo.json`: sidecars
 * (K-6) and components (K-7). Both are read-only lists here.
 *
 * Lifted out of `SidecarsPane.vue` and `ComponentsPane.vue`.
 */
export function useSidecars(name) {
  const sidecars = ref([]);
  const { run, busy: loading, error } = useAsyncAction();

  const load = () =>
    run(async () => {
      sidecars.value = asList(await api.projectSidecars(name.value));
    });

  return { sidecars, error, loading, load };
}

export function useComponents(name) {
  const components = ref([]);
  const error = ref(null);

  async function load() {
    error.value = null;
    try {
      components.value = asList(await api.projectComponents(name.value));
    } catch (e) {
      components.value = [];
      error.value = e;
    }
  }

  return { components, error, load };
}
