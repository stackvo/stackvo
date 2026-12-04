import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * `git bisect` on one project, with the environment drift each commit carries.
 *
 * Never polled: a bisect only moves when somebody presses a button.
 *
 * Lifted out of `BisectPane.vue`.
 */
export function useBisect(name) {
  const status = ref(null);
  const error = ref(null);
  const busy = ref(false);

  // Sensible defaults, and only these two: `HEAD` is where somebody noticed the
  // problem and a revision they have to think about is the other end. Guessing
  // the good one would be guessing the answer.
  const bad = ref('HEAD');
  const good = ref('');

  const running = computed(() => status.value?.running === true);
  const found = computed(() => status.value?.culprit ?? null);
  const drift = computed(() => status.value?.drift ?? []);

  async function refresh() {
    try {
      status.value = await api.bisectStatus(name.value);
      error.value = null;
    } catch (e) {
      // Kept on screen rather than blanking the pane: "I could not ask git" and
      // "no bisect is running" are different answers.
      error.value = e;
    }
  }

  /**
   * Not `useAsyncAction`: a refusal re-asks git *inside* the busy window, so
   * the buttons stay disabled until the pane knows where git was left.
   */
  async function run(fn) {
    busy.value = true;
    error.value = null;
    try {
      status.value = await fn();
    } catch (e) {
      error.value = e;
      // The refusal may have left git somewhere; ask rather than assume.
      await refresh();
    } finally {
      busy.value = false;
    }
  }

  const start = () => run(() => api.bisectStart(name.value, bad.value.trim(), good.value.trim()));
  const mark = (verdict) => run(() => api.bisectMark(name.value, verdict));
  const reset = () =>
    run(async () => {
      await api.bisectReset(name.value);
      return await api.bisectStatus(name.value);
    });

  return { status, error, busy, bad, good, running, found, drift, refresh, start, mark, reset };
}
