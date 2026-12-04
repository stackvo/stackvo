import { computed, getCurrentScope, onScopeDispose, ref } from 'vue';
import { usePrefsStore } from '@/stores/prefs';
import { CHANNEL_PREFERENCE, channelOf, checkForUpdate, updatesConfigured } from '@/lib/updates';

/**
 * Signed updates, from the two places that ask: the shell once at launch, and
 * the Settings page whenever it is opened.
 *
 * The check lived in Settings alone: it ran when that page was opened and
 * nowhere else, so an install whose owner never opened Settings never heard of
 * a release — 0.2.0 had three successors before anyone running it was told,
 * and the first was a security bump. The shell's half is `notice()`; the page's
 * is `check()`, `install()` and the channel switch. Both ask the same endpoint
 * with the same channel, so a stable install is not told about a beta.
 *
 * Per call: the notice and the page's state are different lifetimes.
 *
 * @param {{ error?: import('vue').Ref<any> }} [options]
 *   `error` is the caller's error line, which a failed check writes into.
 */
export function useUpdater({ error = ref(null) } = {}) {
  const prefs = usePrefsStore();

  /** Null until asked; false means this build has no key to verify against. */
  const ready = ref(null);
  const update = ref(null);
  const progress = ref(null);
  const checking = ref(false);

  /** The version the launch-time check found, or null. */
  const found = ref(null);

  let disposed = false;
  if (getCurrentScope()) onScopeDispose(() => (disposed = true));

  /** Ask the Rust side whether this build can verify an update at all. */
  async function configure() {
    ready.value = await updatesConfigured();
    return ready.value;
  }

  /**
   * The page's check.
   *
   * The channel travels with the check, so `updater_offer` can refuse a beta
   * manifest to an install that wants stable. Loaded here rather than assumed
   * loaded: the page does not await its preferences on mount, and a check that
   * ran ahead of them would ask for stable on behalf of a beta install.
   *
   * ## Why every failure here is `PERMISSION_DENIED`
   *
   * Because there is only one. `checkForUpdate` answers null for every
   * ordinary failure — offline, an endpoint that is down, a manifest the plugin
   * cannot read — so that an app opened on a train does not show an error
   * banner, and it rethrows exactly one thing: a bundle whose signature did not
   * verify against the key compiled into this build. The preferences read
   * cannot reject (`stores/prefs.js` answers `{}` on a failed read), and there
   * is no Rust `updates_check` command to fail on its own: the plugin's
   * `check()` runs in the webview. A signature failure is a security event, not
   * a network hiccup, and "permission was not granted" is the code that says
   * the install refused it.
   */
  async function check() {
    checking.value = true;
    try {
      const loaded = prefs.prefs ?? (await prefs.load());
      update.value = await checkForUpdate({ channel: channelOf(loaded) });
    } catch (e) {
      error.value = { code: 'PERMISSION_DENIED', message: e.message };
    } finally {
      checking.value = false;
    }
  }

  async function install() {
    await update.value.install((p) => (progress.value = p));
  }

  /**
   * Whether this install also takes pre-releases.
   *
   * One preference, two readers: the Rust side chooses the endpoint list from
   * it when the app starts, and the check above hands it to `updater_offer`.
   * The switch therefore says "next launch" — until then the plugin keeps the
   * endpoints this launch chose, which `channel.rs` shows is a safe list in
   * both directions. The re-check after saving is for the other half: a beta
   * install that reads a stable manifest is still offered it.
   */
  const betaChannel = computed(() => channelOf(prefs.prefs) === 'beta');

  /** @param {boolean} beta */
  async function setChannel(beta) {
    await prefs.set({ [CHANNEL_PREFERENCE]: beta ? 'beta' : 'stable' });
    if (ready.value) await check();
  }

  /**
   * The shell's check: once, after the boot, said in one line.
   *
   * Offline is silent (`checkForUpdate` answers null), an unconfigured build
   * never asks, and an answer that arrives after the shell is gone is dropped.
   */
  async function notice() {
    if (!(await updatesConfigured())) return;
    const next = await checkForUpdate({ channel: channelOf(prefs.prefs) }).catch(() => null);
    if (next && !disposed) found.value = next.version;
  }

  function dismiss() {
    found.value = null;
  }

  return {
    ready,
    update,
    progress,
    checking,
    betaChannel,
    found,
    configure,
    check,
    install,
    setChannel,
    notice,
    dismiss,
  };
}
