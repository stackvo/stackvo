import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * What a project depends on, read from its lock files, and — only when asked —
 * which of those versions have published advisories.
 *
 * Two verbs because they disclose different things: `read` stays on this
 * machine, `ask` sends the dependency versions to `api.osv.dev`.
 *
 * Lifted out of `DependenciesPane.vue`.
 */
export function useDependencies(name) {
  const report = ref(null);
  // One error line for both; `busyKey` says which is running.
  const { run, busyKey, error } = useAsyncAction();
  const reading = computed(() => busyKey.value === 'read');
  const asking = computed(() => busyKey.value === 'ask');

  const advisories = computed(() => report.value?.advisories ?? null);
  const hosts = computed(() => Object.entries(report.value?.hosts ?? {}));

  const read = () =>
    run(async () => {
      try {
        report.value = await api.depsReport(name.value);
      } catch (e) {
        report.value = null;
        throw e;
      }
    }, 'read');

  // On failure the local half stays on screen. A failed query must not read as
  // a clean result, and `advisories` staying null is exactly what says "nobody
  // asked".
  const ask = () =>
    run(async () => {
      report.value = await api.depsAdvisories(name.value);
    }, 'ask');

  return { report, error, reading, asking, advisories, hosts, read, ask };
}
