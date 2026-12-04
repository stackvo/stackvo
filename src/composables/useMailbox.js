import { ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { api } from '@/lib/ipc';
import { confirm } from '@/lib/confirm';

/**
 * The inbox, for whichever catcher this checkout has.
 *
 * `mail_status` names the service rather than this matching on "mailhog": the
 * upstream template still installs the unmaintained image, Mailpit is where the
 * ecosystem went, and which one is present is the Rust side's answer.
 *
 * Two screens read it — the Mail page and the inbox tab of the service sheet —
 * and each had its own copy of the status, list, body and clear calls, the
 * same confirm and the same error handling. The error ref is the caller's, so
 * a refusal lands on the line that screen already shows.
 *
 * @param {import('vue').Ref<any>} [error]
 * @param {{ limit?: number, keepOnError?: boolean }} [options] how many messages
 *   a load asks for, and whether a failed load leaves the last list on screen —
 *   the Mail page polls, and one missed poll should not empty it.
 */
export function useMailbox(error = ref(null), { limit = 50, keepOnError = false } = {}) {
  const { t } = useI18n();

  /** `mail_status`'s answer: which catcher, whether it is up, how many messages. */
  const status = ref(null);
  const messages = ref([]);
  const loading = ref(false);
  const clearing = ref(false);
  /** The open message's id, and its body once fetched. */
  const selected = ref(null);
  const body = ref(null);

  /**
   * Read the status and, when the catcher is up, the list.
   *
   * Search runs server-side, so Mailpit's own syntax (`from:`, `to:`,
   * `subject:`, quoted phrases) works — reimplementing a filter here would be a
   * second, worse query language over a subset of the data.
   *
   * @param {string} [query]
   * @returns {Promise<boolean>} whether it answered; a failure is in `error`.
   */
  async function load(query = '') {
    loading.value = true;
    try {
      status.value = await api.mailStatus();
      const q = query.trim();
      messages.value = !status.value?.running
        ? []
        : q
          ? await api.mailSearch(q, limit)
          : await api.mailMessages(limit);
      return true;
    } catch (e) {
      error.value = e;
      if (!keepOnError) messages.value = [];
      return false;
    } finally {
      loading.value = false;
    }
  }

  /**
   * Fetch one message's body into `body`.
   *
   * When a message is opened, not with the list: a body per row would be fifty
   * requests to render a screen showing subjects.
   *
   * @param {string | null} id
   * @returns {Promise<boolean>} whether a body was fetched.
   */
  async function readMessage(id) {
    body.value = null;
    if (!id) return false;
    try {
      body.value = await api.mailMessage(id);
      return true;
    } catch (e) {
      error.value = e;
      return false;
    }
  }

  /**
   * Empty the inbox, after asking. `after` runs inside the same try — a reload,
   * usually — so its failure is reported too.
   *
   * @param {() => any} [after]
   * @returns {Promise<boolean>} whether it was cleared.
   */
  async function clear(after) {
    if (!(await confirm(t('mail.confirmClear'), t('mail.clear')))) return false;
    clearing.value = true;
    try {
      await api.mailClear();
      await after?.();
      return true;
    } catch (e) {
      error.value = e;
      return false;
    } finally {
      clearing.value = false;
    }
  }

  // The Mail page's own acts on one message. They throw, and the page reports
  // them where it already does.

  /** @param {string} id */
  const htmlCheck = (id) => api.mailHtmlCheck(id);
  /** @param {string} id */
  const linkCheck = (id) => api.mailLinkCheck(id);
  /** @param {string} id @param {string} partId @param {string} path */
  const saveAttachment = (id, partId, path) => api.mailAttachmentSave(id, partId, path);
  /** @param {string} id @param {string[]} to */
  const release = (id, to) => api.mailRelease(id, to);
  /** @param {string} id */
  const remove = (id) => api.mailDelete(id);

  /**
   * Switch the installed catcher on, or just start it when it is already
   * marked on and only the container is down.
   *
   * @param {string} id the instance `mail_status` named.
   */
  const switchOn = (id) => (status.value?.enabled ? api.instanceStart(id) : api.instanceEnable(id));

  return {
    error,
    status,
    messages,
    loading,
    clearing,
    selected,
    body,
    load,
    readMessage,
    clear,
    htmlCheck,
    linkCheck,
    saveAttachment,
    release,
    remove,
    switchOn,
  };
}
