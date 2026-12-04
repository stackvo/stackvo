import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * The lifecycle hooks a project declares, and the consent that lets them run.
 *
 * Lifted out of `HooksPane.vue`.
 */
export function useHooks(name) {
  const plans = ref([]);
  // One error line for both: reading the plan and answering it.
  const { run, busyKey, error } = useAsyncAction();
  const loading = computed(() => busyKey.value === 'load');
  const saving = computed(() => busyKey.value === 'save');

  /** Only events this project actually declares — an empty one is not a row. */
  const declared = computed(() => asList(plans.value).filter((plan) => plan.steps?.length));

  const anyHost = computed(() =>
    declared.value.some((plan) => plan.steps.some((step) => step.kind === 'host'))
  );

  /** The digest is the same across every plan; the first one that has it will do. */
  const digest = computed(() => declared.value.find((plan) => plan.digest)?.digest ?? null);

  const awaitingConsent = computed(() =>
    declared.value.some((plan) => plan.steps.some((step) => step.blocked === 'needs-consent'))
  );

  /** Policy blocks are not something the user can answer, so they are said once. */
  const policyBlock = computed(() => {
    const blocked = declared.value
      .flatMap((plan) => plan.steps)
      .map((step) => step.blocked)
      .find((reason) => reason === 'policy-off' || reason === 'policy-host');
    return blocked ?? null;
  });

  const load = () =>
    run(async () => {
      plans.value = asList(await api.projectHooksPlan(name.value));
    }, 'load');

  const decide = (fn) =>
    run(async () => {
      plans.value = asList(await fn());
    }, 'save');

  const approve = () => decide(() => api.projectHooksApprove(name.value, digest.value));
  const revoke = () => decide(() => api.projectHooksRevoke(name.value));

  return {
    plans,
    error,
    loading,
    saving,
    declared,
    anyHost,
    digest,
    awaitingConsent,
    policyBlock,
    load,
    approve,
    revoke,
  };
}
