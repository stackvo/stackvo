import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { api } from '@/lib/ipc';
import { useCopyTick } from '@/composables/useCopyTick';

/**
 * The icon a credential gets, from what the key is rather than from a list
 * someone has to maintain per service.
 *
 * @param {string} key
 */
export function credentialIcon(key) {
  if (/PASSWORD|PASS|SECRET|TOKEN/.test(key)) return { icon: 'mdi-lock', color: 'error' };
  if (/USER/.test(key)) return { icon: 'mdi-account', color: 'success' };
  if (/DATABASE|\bDB\b/.test(key)) return { icon: 'mdi-database', color: 'info' };
  if (/PORT/.test(key)) return { icon: 'mdi-ethernet', color: 'purple' };
  if (/HOST|SERVER|URL/.test(key)) return { icon: 'mdi-server-network', color: 'primary' };
  return { icon: 'mdi-information-outline', color: 'grey' };
}

/**
 * How to reach a service from a client: its two connection strings, the
 * desktop clients that open them, and its credentials, masked until asked for.
 *
 * Lifted out of `ServiceDetailSheet`, which keeps the markup. The error ref is
 * the sheet's, so a refusal lands on the line it already shows.
 *
 * @param {() => any} service the row being read, or null.
 * @param {import('vue').Ref<any>} [error]
 */
export function useServiceConnection(service, error = ref(null)) {
  const { t } = useI18n();
  const { copied, copy } = useCopyTick();

  /** Values revealed by an explicit click, keyed by their `.env` name. */
  const revealed = ref({});

  const isRevealed = (credential) => revealed.value[credential.envKey] !== undefined;

  /**
   * Show a masked value, or put it back.
   *
   * Hiding drops the value rather than parking it out of sight, so what the
   * component holds is exactly what is on screen. Showing it again is another
   * read of a local file, which costs nothing.
   */
  async function toggleReveal(credential) {
    if (isRevealed(credential)) {
      const next = { ...revealed.value };
      delete next[credential.envKey];
      revealed.value = next;
      return;
    }

    try {
      // Keyed on `envKey` because that is what the row is keyed on, but asked for
      // by `key`: the boundary dispatches to the instance table or to `.env`, and
      // an instance's setting is called `ROOT_PASSWORD` there. Asking with the
      // `.env` spelling is what made the eye answer "not set in .env" over a
      // password a migrated workspace does have.
      revealed.value = {
        ...revealed.value,
        [credential.envKey]: await api.serviceReveal(service().id, credential.key),
      };
    } catch (e) {
      error.value = e;
    }
  }

  /**
   * The two addresses this service answers on, or null when it has none.
   *
   * Null is the normal answer for most rows — an admin UI is opened at its
   * domain, which is a row above — so the whole section is hidden rather than
   * shown empty.
   */
  const connection = ref(null);
  /** Set once the user has asked for the password; dropped when the sheet moves. */
  const connectionRevealed = ref(false);

  async function loadConnection(row, reveal = false) {
    if (!row) return;
    try {
      connection.value = await api.serviceConnection(row.id, reveal);
      connectionRevealed.value = reveal;
    } catch (e) {
      error.value = e;
      connection.value = null;
    }
  }

  /**
   * The desktop clients on this machine that open this service's kind of address.
   *
   * Empty is the normal answer and the button is hidden for it — most services
   * have no connection string at all, and AMQP or SMTP has one no database client
   * takes. The list is fetched rather than derived from the URI's scheme, because
   * whether a client handles a scheme is a fact about that client: Redis Insight
   * is installed on the machine this was written on and registers only
   * `redisinsight`, so it is not offered for `redis://` and the button would have
   * launched an app that ignores the address it was given.
   */
  const dbClients = ref([]);

  async function loadDbClients(row) {
    if (!row) {
      dbClients.value = [];
      return;
    }
    try {
      dbClients.value = await api.serviceDbClients(row.id);
    } catch {
      // A picker that cannot be built is a picker that is not shown; the copy
      // button beside it still works and is what this replaces.
      dbClients.value = [];
    }
  }

  /**
   * Hand the address over.
   *
   * The password crosses in the string, because one with bullets in it does not
   * connect — the same distinction `copyUri` makes between reading a secret and
   * using one, and this is the second.
   */
  async function openInClient(client) {
    try {
      await api.serviceOpenInClient(service().id, client ?? '');
    } catch (e) {
      error.value = e;
    }
  }

  /**
   * Copy the string that works, while the screen keeps showing bullets.
   *
   * A masked URI on the clipboard is a string that fails to connect, so this
   * fetches the real one — the same deliberate ask the eye makes — and does not
   * put it on screen. Revealing and copying are different intentions: one is "let
   * me read it", the other "let me use it", and only the first belongs in a
   * screenshot.
   */
  async function copyUri(endpoint) {
    let value = endpoint.uri;
    if (connection.value?.masked) {
      try {
        const live = await api.serviceConnection(service().id, true);
        value = endpoint.key === 'host' ? live?.fromHost?.uri : live?.fromContainer?.uri;
      } catch (e) {
        error.value = e;
        return;
      }
    }
    await copy(value, `uri-${endpoint.key}`);
  }

  /**
   * The endpoints in the order they are read, with the label each one needs.
   *
   * The host address comes first because it is the one somebody has open a
   * client for. `fromHost` is null when a running container publishes nothing,
   * and that row is dropped rather than filled with an address that would fail.
   */
  const endpoints = computed(() => {
    if (!connection.value) return [];
    return [
      connection.value.fromHost && {
        key: 'host',
        label: t('servicesView.fromHost'),
        hint: t('servicesView.fromHostHint'),
        icon: 'mdi-laptop',
        ...connection.value.fromHost,
      },
      {
        key: 'container',
        label: t('servicesView.fromContainer'),
        hint: t('servicesView.fromContainerHint'),
        icon: 'mdi-docker',
        ...connection.value.fromContainer,
      },
    ].filter(Boolean);
  });

  /**
   * A different service: a revealed password does not follow the sheet to it.
   * Then read this one's connection and clients.
   */
  function reload(row) {
    revealed.value = {};
    connection.value = null;
    connectionRevealed.value = false;
    dbClients.value = [];
    loadConnection(row);
    loadDbClients(row);
  }

  return {
    error,
    copied,
    revealed,
    isRevealed,
    toggleReveal,
    connection,
    connectionRevealed,
    loadConnection,
    dbClients,
    openInClient,
    copyUri,
    endpoints,
    reload,
  };
}
