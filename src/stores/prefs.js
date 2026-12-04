import { defineStore } from 'pinia';
import { ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * `preferences.json`, read once and written through one place.
 *
 * It had four owners. `usePreferences` kept the file in a module-scoped ref,
 * the appearance store read it again and wrote its own key without telling
 * that ref, and the favourites list, the usage card and `setLocale` each called
 * `prefs_get`/`prefs_set` themselves. So the boot read the file twice, and a
 * theme change left the copy the Settings page renders one write behind.
 *
 * Everything that reads or writes a preference now comes through here, and
 * `prefs` is the answer the last read or write gave back — `prefs_set` returns
 * the whole merged file, so a write is also a read and nobody's copy goes
 * stale.
 *
 * ## One read, not one per caller
 *
 * `load` reads the file the first time it is called and answers from memory
 * after that; a second caller while the first read is in flight waits for the
 * same one. `reload` is the deliberate re-read, for the one screen that edits
 * keys Rust can also write (the close dialog's "remember this" goes through
 * `window_close_action`, not through here).
 *
 * A failed read is a fresh start rather than an error — `commands::prefs_get`
 * already backs up a corrupt file and answers with defaults, so what is left is
 * a transport failure — and it is not remembered: the next `load` tries again.
 */
export const usePrefsStore = defineStore('prefs', () => {
  /** The file as last read or written; `null` until the first read lands. */
  const prefs = ref(null);
  const loaded = ref(false);
  /** @type {Promise<Record<string, any>> | null} */
  let pending = null;

  /** @returns {Promise<Record<string, any>>} */
  function read() {
    pending ??= api
      .prefsGet()
      .then((value) => {
        // Kept as answered, null included: the shell reads a null as "not
        // read yet" and holds the welcome tour back, as it always has.
        prefs.value = value;
        loaded.value = true;
        return prefs.value;
      })
      .catch(() => {
        prefs.value = {};
        return prefs.value;
      })
      .finally(() => {
        pending = null;
      });
    return pending;
  }

  /** The file, read at most once. Never rejects. */
  async function load() {
    if (loaded.value) return prefs.value;
    return read();
  }

  /** Read the file again, whatever is already held. Never rejects. */
  function reload() {
    return read();
  }

  /**
   * Merge `patch` into the file and keep what comes back.
   *
   * `prefs_set` merges shallowly at the top level, so a key holding an object
   * or a list must be sent whole. Rejects when the write fails; whether that is
   * worth telling anybody is the caller's decision.
   *
   * `loaded` is left alone: a write answers with the whole file, but a write
   * before the first read must not stop that read from happening.
   *
   * @param {Record<string, any>} patch
   */
  async function set(patch) {
    const merged = await api.prefsSet(patch);
    // Rust always answers with the merged file. A missing answer is merged here
    // rather than kept, or one empty reply would forget every other key.
    prefs.value = merged ?? { ...prefs.value, ...patch };
    return prefs.value;
  }

  /** For tests, which must not inherit another test's read. */
  function reset() {
    prefs.value = null;
    loaded.value = false;
    pending = null;
  }

  return { prefs, loaded, load, reload, set, reset };
});
