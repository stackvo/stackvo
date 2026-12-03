import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/** The editor is a list so a half-typed key does not vanish on re-render. */
function toRows(env) {
  return Object.entries(env || {}).map(([key, value]) => ({ key, value }));
}

function toMountRows(list) {
  return (list || []).map((m) => ({
    source: m.source,
    target: m.target,
    readOnly: m.readOnly,
  }));
}

/**
 * A project's site settings — environment variables, directory listing, the
 * SSH agent — and the host directories mounted beside it.
 *
 * `onApply()` is called after either save lands: both are compose overlays,
 * and the running container is still the old one until it is recreated.
 *
 * Lifted out of `SitePane.vue`.
 *
 * @param {import('vue').Ref<string>} name
 * @param {import('vue').Ref<string>} runtime
 * @param {{ onApply?: () => void }} [options]
 */
export function useSite(name, runtime, { onApply = () => {} } = {}) {
  const settings = ref(null);
  const rows = ref([]);
  const { run, busy, error } = useAsyncAction();

  /**
   * Host directories beside the project.
   *
   * `stored` is what the backend last answered, with whether each row is
   * approved on this machine; `mounts` is the editor. They are kept apart so a
   * row being typed does not lose its status chip, and so the chip always
   * describes what is on disk rather than what is in the text field.
   */
  const stored = ref([]);
  const mounts = ref([]);
  const { run: runMounts, busy: mountsBusy, error: mountsError } = useAsyncAction();

  /** The stored row an edited row still matches, for its status chip. */
  function storedFor(row) {
    return stored.value.find(
      (s) => s.source === row.source && s.target === row.target && s.readOnly === row.readOnly
    );
  }

  const pendingMounts = computed(() => stored.value.some((s) => !s.approved && !s.error));

  /** Node projects have a compose service too, so the variables apply there. */
  const applies = computed(() => !!runtime.value);

  async function load() {
    if (!applies.value) return;
    error.value = null;
    try {
      settings.value = await api.siteSettings(name.value);
      rows.value = toRows(settings.value.env);
      stored.value = await api.siteMounts(name.value);
      mounts.value = toMountRows(stored.value);
    } catch (e) {
      error.value = e;
    }
  }

  /**
   * Saving is approving: every row sent is mounted on this machine from now on.
   * The backend refuses the whole list when one row does not resolve, so the
   * rows are only replaced from its answer, never from what was typed.
   */
  const saveMounts = () =>
    runMounts(async () => {
      const list = mounts.value
        .map((m) => ({ source: m.source.trim(), target: m.target.trim(), readOnly: m.readOnly }))
        .filter((m) => m.source && m.target);
      stored.value = await api.siteMountsSave(name.value, list);
      mounts.value = toMountRows(stored.value);
      onApply();
    });

  /**
   * Blank rows are dropped rather than sent: an empty key is what a row that is
   * being typed looks like, and the backend refusing it would turn every save
   * during editing into an error.
   */
  const save = (patch = {}) =>
    run(async () => {
      const env = {};
      for (const row of rows.value) {
        const key = row.key.trim();
        if (key) env[key] = row.value;
      }
      settings.value = await api.siteSave(
        name.value,
        env,
        patch.directoryListing ?? settings.value.directoryListing,
        patch.sshAgent ?? settings.value.sshAgent
      );
      rows.value = toRows(settings.value.env);
      onApply();
    });

  return {
    settings,
    rows,
    busy,
    error,
    stored,
    mounts,
    mountsBusy,
    mountsError,
    storedFor,
    pendingMounts,
    applies,
    load,
    saveMounts,
    save,
  };
}
