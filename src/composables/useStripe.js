import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * The Stripe CLI listener for one project: its key, and forwarding webhooks
 * to a path on the project's own domain.
 *
 * Lifted out of `StripePane.vue`.
 */
export function useStripe(name) {
  const status = ref(null);
  const key = ref('');
  const path = ref('/stripe/webhook');
  const { run, busy, error } = useAsyncAction();

  const listener = computed(() => status.value);

  /** The status call answers for every project; only this one's row matters. */
  async function load() {
    try {
      const all = asList(await api.stripeStatus());
      status.value = all.find((s) => s.project === name.value) ?? null;
    } catch {
      status.value = null;
    }
  }

  const saveKey = (value) =>
    run(async () => {
      await api.stripeKeySet(name.value, value);
      key.value = '';
      await load();
    });

  const start = () =>
    run(async () => {
      await api.stripeStart(name.value, path.value, []);
      // The signing secret appears in the log a moment after the container is
      // up, so the first read is usually empty — the same shape the tunnel's
      // URL has, and polled for the same reason.
      for (let i = 0; i < 10 && !status.value?.signingSecret; i += 1) {
        await new Promise((r) => setTimeout(r, 1000));
        await load();
      }
    });

  const stop = () =>
    run(async () => {
      await api.stripeStop(name.value);
      await load();
    });

  return { status, key, path, busy, error, listener, load, saveKey, start, stop };
}
