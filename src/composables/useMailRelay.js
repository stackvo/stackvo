import { ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * Where a released message is sent through.
 *
 * Lifted out of `MailRelayPane` so the pane owns markup and nothing else. The
 * password is write-only: it goes to the OS keystore and comes back as
 * `hasPassword`. Left empty the stored one is untouched; `forgetPassword`
 * removes it.
 */
export function useMailRelay() {
  const relay = ref(null);
  const password = ref('');
  const recipients = ref('');
  const busy = ref(false);
  const error = ref(null);

  async function load() {
    try {
      relay.value = await api.mailRelayGet();
      recipients.value = (relay.value.allowedRecipients ?? []).join(', ');
    } catch {
      relay.value = null;
    }
  }

  async function save() {
    busy.value = true;
    error.value = null;
    try {
      relay.value = await api.mailRelaySet(
        {
          enabled: relay.value.enabled,
          host: relay.value.host,
          port: Number(relay.value.port) || 0,
          username: relay.value.username,
          security: relay.value.security,
          from: relay.value.from,
          allowedRecipients: recipients.value
            .split(',')
            .map((a) => a.trim())
            .filter(Boolean),
        },
        // Empty means "leave the stored one alone"; `forgetPassword` sends ''.
        password.value ? password.value : null
      );
      password.value = '';
      recipients.value = (relay.value.allowedRecipients ?? []).join(', ');
    } catch (e) {
      error.value = e;
    } finally {
      busy.value = false;
    }
  }

  function forgetPassword() {
    password.value = '';
    return api.mailRelaySet(relay.value, '').then(load);
  }

  return { relay, password, recipients, busy, error, load, save, forgetPassword };
}
