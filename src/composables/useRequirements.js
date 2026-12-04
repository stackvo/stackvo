import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';

/**
 * The services a project says it needs, the ones it looks like it needs, and
 * the preset it ships — and writing any of those into the workspace.
 *
 * `onApply(services)` is called once a write has landed, with the profiles to
 * start; regenerating and starting is the caller's, because it is a long
 * operation with its own progress console. It is called before the re-read,
 * as the pane always did.
 *
 * Not `useAsyncAction`: a failed write re-reads first and reports after, and
 * the re-read clears the same error line.
 *
 * Lifted out of `RequirementsPane.vue`.
 *
 * @param {import('vue').Ref<string>} name
 * @param {{ onApply?: (services: string[]) => void }} [options]
 */
export function useRequirements(name, { onApply = () => {} } = {}) {
  const state = ref({ declared: [], suggested: [], plan: null, preset: null });
  const picked = ref([]);
  const error = ref(null);
  const loading = ref(false);
  const busy = ref(false);
  const written = ref(false);

  const missing = computed(() => state.value.declared.filter((s) => s.known && !s.enabled));
  const unknown = computed(() => state.value.declared.filter((s) => !s.known));
  const empty = computed(
    () => !state.value.declared.length && !state.value.suggested.length && !state.value.preset
  );

  /**
   * The preset this project ships, when applying it would still change
   * something.
   *
   * Hidden once the stack already matches, which is the state a project sits in
   * after somebody applied it: a permanent banner saying "there is a preset"
   * would be a line nobody reads by the third visit, and the moment it matters
   * is the first open after a clone.
   */
  const presetPending = computed(() => {
    const offer = state.value.preset;
    return offer?.plan?.changes?.length ? offer : null;
  });

  /** The profiles to start after applying: what was declared and exists. */
  const startable = computed(() => state.value.declared.filter((s) => s.known).map((s) => s.id));

  async function load() {
    loading.value = true;
    error.value = null;
    try {
      // Rebuilt into the shape this pane guarantees rather than assigned
      // wholesale. Every computed reads `state.declared.length`, so a boundary
      // that answers nothing — a command that resolves undefined — replaced the
      // object with `undefined` and the pane threw while rendering, outside any
      // caller's `await`. Same reasoning as `asList`, which exists because a
      // field is read off whatever the boundary handed back.
      // The contract renders this reply as an opaque record; its fields are
      // read defensively below, so `any` claims nothing the code relies on.
      const answer = /** @type {any} */ (await api.projectRequirements(name.value));
      state.value = {
        declared: asList(answer?.declared),
        suggested: asList(answer?.suggested),
        plan: answer?.plan ?? null,
        preset: answer?.preset ?? null,
      };
      picked.value = state.value.suggested.map((s) => s.service);
    } catch (e) {
      error.value = e;
    } finally {
      loading.value = false;
    }
  }

  /** One write, then a re-read; on failure the re-read comes before the error. */
  async function write(fn) {
    busy.value = true;
    error.value = null;
    try {
      await fn();
      await load();
    } catch (e) {
      await load();
      error.value = e;
    } finally {
      busy.value = false;
    }
  }

  /**
   * Applying it goes through `preset_apply`, the same command the Settings
   * import uses — re-planned inside `apply`, so a `.env` that moved between
   * opening the page and the click is not overwritten with a stale diff.
   */
  async function applyPreset() {
    const offer = presetPending.value;
    if (!offer) return;
    await write(async () => {
      await api.presetApply(offer.path);
      onApply(startable.value);
    });
  }

  /** Write the picked suggestions into the manifest, alongside what is declared. */
  const declare = () =>
    write(async () => {
      const ids = [...state.value.declared.map((s) => s.id), ...picked.value];
      await api.projectRequirementsDeclare(name.value, ids);
      written.value = true;
    });

  const apply = () =>
    write(async () => {
      const services = startable.value;
      await api.projectRequirementsApply(name.value);
      onApply(services);
    });

  return {
    state,
    picked,
    error,
    loading,
    busy,
    written,
    missing,
    unknown,
    empty,
    presetPending,
    startable,
    load,
    applyPreset,
    declare,
    apply,
  };
}
