import { ref } from 'vue';
import { api } from '@/lib/ipc';
import { i18n, loadLocalePacks, setLocale } from '@/i18n';

/**
 * Language packs on this machine: listing them, starting one from the English
 * catalogue, and deleting one.
 *
 * Lifted out of `LocalisationPane` so the pane owns markup and nothing else.
 * Per call: one pane reads it. How much of a pack is translated is worked out
 * in the pane, against the English catalogue vue-i18n already holds.
 */
export function useLocalePacks() {
  const packs = ref([]);
  const busy = ref(false);
  const packError = ref(null);

  async function loadPacks() {
    try {
      packs.value = (await api.localePacks()) ?? [];
    } catch {
      packs.value = [];
    }
  }

  /**
   * Start a pack from the English catalogue.
   *
   * English, not a machine translation of it: a missing string that falls back
   * to English is honest, and a fabricated one is a sentence somebody has to
   * find and disbelieve. What the translator gets is every key with the
   * original beside it, which is what a translation file is.
   *
   * @param {string} tag
   * @returns {Promise<boolean>} whether the pack was written.
   */
  async function startPack(tag) {
    busy.value = true;
    packError.value = null;
    try {
      const messages = {
        ...i18n.global.getLocaleMessage('en'),
        // The pack names itself: this app cannot hold a label for a language it
        // has never heard of, so the picker reads it out of the file.
        language: { label: tag },
      };
      // `$vuetify` is the library's own catalogue and is not this app's to hand
      // to a translator; it ships in Vuetify for dozens of languages already.
      delete messages.$vuetify;
      await api.localePackWrite(tag, messages);
      await loadPacks();
      await loadLocalePacks();
      return true;
    } catch (e) {
      packError.value = e;
      return false;
    } finally {
      busy.value = false;
    }
  }

  /**
   * Delete a pack, and leave it first if it is the language on screen.
   *
   * @param {string} tag
   */
  async function removePack(tag) {
    busy.value = true;
    try {
      await api.localePackDelete(tag);
      if (i18n.global.locale.value === tag) await setLocale('en');
      await loadPacks();
    } catch (e) {
      packError.value = e;
    } finally {
      busy.value = false;
    }
  }

  return { packs, busy, packError, loadPacks, startPack, removePack };
}
