import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * The development-name responder and the machine's resolver pointing at it.
 *
 * Lifted out of `DnsPane` so the pane owns markup and nothing else. Per call:
 * one pane reads it. Two switches and a test share one error line, so they
 * share one action: `busy` is a switch being applied, `testing` is the check.
 */
export function useDns() {
  const status = ref(null);
  const check = ref(null);
  const { run, busyKey, error } = useAsyncAction();
  const busy = computed(() => busyKey.value === 'apply');
  const testing = computed(() => busyKey.value === 'test');

  /** Nothing this app can apply — the pane shows the line instead of a switch. */
  const manual = computed(() => status.value?.mechanism === 'manual');
  /** A mechanism exists but no password prompt does. Linux without polkit. */
  const readOnly = computed(() => !manual.value && status.value?.writable === false);

  const apply = (fn) =>
    run(async () => {
      status.value = await fn();
    }, 'apply');

  const load = () => apply(() => api.dnsStatus());
  const toggle = () => apply(() => (status.value?.listening ? api.dnsStop() : api.dnsStart()));
  const toggleResolver = () =>
    apply(() => (status.value?.configured ? api.dnsResolverRemove() : api.dnsResolverInstall()));

  /**
   * The status is reloaded with the check: a machine that was pointed at us and
   * has since had its resolver changed underneath the app would otherwise keep
   * a stale switch position beside a fresh failure.
   */
  const test = () =>
    run(async () => {
      check.value = await api.dnsCheck();
      status.value = await api.dnsStatus();
    }, 'test');

  return {
    status,
    check,
    error,
    busy,
    testing,
    manual,
    readOnly,
    load,
    toggle,
    toggleResolver,
    test,
  };
}
