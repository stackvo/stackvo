import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * Laravel Boost's MCP server, registered so it runs inside the container.
 *
 * Everything is read from the project's own files; nothing is written until
 * `register` is called.
 *
 * Lifted out of `BoostPane.vue`.
 */
export function useBoost(name) {
  const report = ref(null);
  const error = ref(null);
  const loading = ref(false);
  /** The `${server}:${file}` currently being written, so one spinner is enough. */
  const writing = ref(null);
  const wrote = ref(null);

  const packages = computed(() => {
    const found = report.value?.packages ?? {};
    return [
      ['laravel/boost', found.boost],
      ['laravel/mcp', found.mcp],
      ['laravel/ai', found.ai],
    ];
  });

  const installed = computed(() => packages.value.some(([, version]) => !!version));

  async function load() {
    loading.value = true;
    error.value = null;
    wrote.value = null;
    try {
      report.value = await api.boostStatus(name.value);
    } catch (e) {
      report.value = null;
      error.value = e;
    } finally {
      loading.value = false;
    }
  }

  async function register(server, file) {
    writing.value = `${server}:${file}`;
    error.value = null;
    try {
      wrote.value = await api.boostRegister(name.value, file, server);
      // Read back rather than patched in place: what the file now says is the
      // answer, and a row this card coloured itself would be this card's
      // opinion of what it just did.
      report.value = await api.boostStatus(name.value);
    } catch (e) {
      error.value = e;
    } finally {
      writing.value = null;
    }
  }

  return { report, error, loading, writing, wrote, packages, installed, load, register };
}
