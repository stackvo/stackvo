import { computed, ref } from 'vue';

/**
 * The busy flag, the error and the try/finally around one async action.
 *
 * `busyKey` says *which* action is running when one pane has several buttons
 * sharing an error line — `run(fn, 'save')` and `busyKey === 'save'` — and
 * `busy` is just "something is". When runs overlap, the flag belongs to the
 * newest: an older one finishing does not switch off a spinner for a newer one.
 *
 * Every failure is kept in `error`, which is cleared when a run starts.
 */
export function useAsyncAction() {
  /** @type {import('vue').Ref<any>} */
  const busyKey = ref(null);
  const busy = computed(() => busyKey.value !== null);
  const error = ref(null);
  let latest = 0;

  /**
   * @template T
   * @param {() => Promise<T> | T} fn
   * @param {any} [key] what `busyKey` holds while it runs; `true` by default.
   * @returns {Promise<T | undefined>} what `fn` returned, or undefined if it threw.
   */
  async function run(fn, key = true) {
    const mine = ++latest;
    busyKey.value = key;
    error.value = null;
    try {
      return await fn();
    } catch (e) {
      error.value = e;
      return undefined;
    } finally {
      if (mine === latest) busyKey.value = null;
    }
  }

  return { run, busy, busyKey, error };
}
