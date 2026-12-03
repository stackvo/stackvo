import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * The project's machine-local override file: its text, and which keys the
 * generator applied or refused.
 *
 * Lifted out of `LocalOverridePane.vue`.
 */
export function useLocalOverride(name) {
  const state = ref(null);
  const text = ref('');
  const dirty = ref(false);
  // One error line for the read and the write.
  const { run, busyKey, error } = useAsyncAction();
  const loading = computed(() => busyKey.value === 'load');
  const saving = computed(() => busyKey.value === 'save');

  const applied = computed(() => asList(state.value?.applied));
  const refused = computed(() => asList(state.value?.refused));

  const load = () =>
    run(async () => {
      state.value = await api.projectLocalRead(name.value);
      text.value = state.value.text;
      dirty.value = false;
    }, 'load');

  /** @returns {Promise<boolean>} whether the file was written. */
  async function save() {
    const done = await run(async () => {
      state.value = await api.projectLocalWrite(name.value, text.value);
      text.value = state.value.text;
      dirty.value = false;
      return true;
    }, 'save');
    return done === true;
  }

  /**
   * Removing the file is saving nothing, which is the same command.
   *
   * A separate `delete` would be a second way to reach one state, and the two
   * would eventually disagree about what happens to the editor afterwards.
   */
  function clear() {
    text.value = '';
    return save();
  }

  return { state, text, dirty, error, loading, saving, applied, refused, load, save, clear };
}
