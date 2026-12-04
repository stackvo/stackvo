import { computed, ref } from 'vue';
import { getActivePinia } from 'pinia';
import { api } from '@/lib/ipc';
import { usePrefsStore } from '@/stores/prefs';
import {
  isEnabled as autostartEnabled,
  enable as enableAutostart,
  disable as disableAutostart,
} from '@tauri-apps/plugin-autostart';

/**
 * The app's own preferences: editor, terminal, browser, close behaviour,
 * autostart.
 *
 * Distinct from the `.env` editor beside it — these are facts about this
 * installation, not about the stack, and they live in `preferences.json` rather
 * than in a file a teammate clones.
 *
 * The file itself belongs to the prefs store (`stores/prefs.js`), which is the
 * one place that reads and writes it; `prefs` here is that store's copy, so the
 * view reading `locale` and `closeBehaviour` and the pane editing them see the
 * same object — and so does the appearance store, which used to write the file
 * behind this one's back.
 *
 * The store is looked up when it is used rather than when this is called:
 * tests reset this between cases before any component, and so before any
 * Pinia, exists.
 */

/** The OS launch registration — not a key in the file, so not the store's. */
const autostart = ref(false);

export function usePreferences() {
  const prefs = computed({
    get: () => usePrefsStore().prefs,
    set: (value) => {
      usePrefsStore().prefs = value;
    },
  });

  /** The file, read once per run and shared with everything else that needs it. */
  async function load() {
    const loaded = await usePrefsStore().load();
    autostart.value = await autostartEnabled().catch(() => false);
    return loaded;
  }

  /**
   * Read the file again. For the pane that edits it: the close dialog's
   * "remember this" is written by Rust, and the pane must show that answer.
   */
  async function reload() {
    const loaded = await usePrefsStore().reload();
    autostart.value = await autostartEnabled().catch(() => false);
    return loaded;
  }

  function set(patch) {
    return usePrefsStore().set(patch);
  }

  /**
   * The OS registration first.
   *
   * If the launch agent refuses — a managed machine, a sandbox — the stored
   * preference must not claim otherwise, so the flag is re-read from the OS
   * rather than assumed from the switch.
   */
  async function toggleAutostart(value) {
    if (value) await enableAutostart();
    else await disableAutostart();
    autostart.value = await autostartEnabled();
    await set({ autostart: autostart.value });
    return autostart.value;
  }

  /**
   * The installed applications the pickers offer. Every key the pickers read is
   * in the fallback too — a missing `browsers` leaves that select bound to
   * undefined instead of empty.
   */
  function availableApps() {
    return api.appsAvailable().catch(() => ({ terminals: [], editors: [], browsers: [] }));
  }

  /** For tests, which must not inherit another test's read. */
  function reset() {
    const pinia = getActivePinia();
    if (pinia) usePrefsStore(pinia).reset();
    autostart.value = false;
  }

  return { prefs, autostart, load, reload, set, toggleAutostart, availableApps, reset };
}

/**
 * What an app picker shows when the user has never touched it.
 *
 * An empty box said nothing about what "Open in terminal" would start, while
 * the back end has always fallen back to the first installed entry. Showing
 * that entry is honest — it is what the button does — and it is deliberately
 * **not** written to `preferences.json`: the fallback should keep tracking what
 * is installed rather than freeze the first answer it ever gave.
 */
export const appDefault = (list) => list?.find((a) => a.default)?.id ?? null;
export const appChoice = (stored, list) => stored ?? appDefault(list);
