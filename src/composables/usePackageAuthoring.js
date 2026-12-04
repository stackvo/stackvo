import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';

/**
 * Writing a catalogue package: scaffold it, lint it, seal it. Each answers with
 * a report, and the last report is what the sheet shows.
 *
 * Lifted out of `PackageAuthorDialog`, which keeps the form.
 */
export function usePackageAuthoring() {
  const report = ref(null);
  const error = ref(null);
  const busy = ref(false);

  const problems = computed(() => asList(report.value?.problems));
  const resealed = computed(() => asList(report.value?.resealed));

  async function run(fn) {
    busy.value = true;
    error.value = null;
    try {
      report.value = await fn();
    } catch (e) {
      error.value = e;
      report.value = null;
    } finally {
      busy.value = false;
    }
  }

  /** Forget the last answer, as the sheet does each time it opens. */
  function reset() {
    report.value = null;
    error.value = null;
  }

  /** @param {string} category @param {string} service @param {string} version @param {string} image */
  const scaffold = (category, service, version, image) =>
    run(() => api.packageScaffold(category, service, version, image));
  /** @param {string} category @param {string} service @param {string} version */
  const lint = (category, service, version) =>
    run(() => api.packageLint(category, service, version));
  /** @param {string} category @param {string} service @param {string} version */
  const seal = (category, service, version) =>
    run(() => api.packageSeal(category, service, version));

  return { report, error, busy, problems, resealed, reset, scaffold, lint, seal };
}
