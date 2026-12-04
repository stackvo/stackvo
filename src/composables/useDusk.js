import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * Laravel Dusk against the project's browser sidecar: the plan, applying it,
 * and the steps that make the browser trust the project's certificate.
 *
 * Lifted out of `DuskPane.vue`.
 */
export function useDusk(name) {
  const plan = ref(null);
  const steps = ref(null);
  // One error line for the read and both buttons.
  const { run, busyKey, error } = useAsyncAction();
  const loading = computed(() => busyKey.value === 'load');
  /** `'apply'` or `'trust'` while that button's call is running. */
  const busy = computed(() => (busyKey.value === 'load' ? null : busyKey.value));

  const load = () =>
    run(async () => {
      try {
        plan.value = await api.duskPlan(name.value);
      } catch (e) {
        plan.value = null;
        throw e;
      }
    }, 'load');

  const apply = () =>
    run(async () => {
      plan.value = await api.duskApply(name.value);
    }, 'apply');

  const trust = () =>
    run(async () => {
      steps.value = null;
      steps.value = await api.duskTrust(name.value);
    }, 'trust');

  return { plan, steps, error, loading, busy, load, apply, trust };
}
