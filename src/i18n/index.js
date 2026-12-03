import { createI18n } from 'vue-i18n';
import { en as vuetifyEn, tr as vuetifyTr } from 'vuetify/locale';
import tr from './locales/tr';
import en from './locales/en';
// Statically, unlike `@/lib/ipc` below: that one is deferred to break a cycle,
// and this one imports nothing. Loading it dynamically added a module
// resolution to the boot chain, which `boot()` awaits — one `flushPromises()`
// in `app-shell.spec.js` stopped being enough and the requirements gate was
// asserted before it had rendered.
import { trayLabels } from '@/lib/trayLabels';

const STORAGE_KEY = 'stackvo.locale';

/**
 * The language for the very first paint, before anything can be asked.
 *
 * `localStorage` only, and only as a cache of a decision already made
 * elsewhere: the authority is `preferences.json`, which the tray reads too, and
 * reaching it means an IPC round trip that the module's own evaluation cannot
 * wait for. `syncLocale` below reconciles the two as soon as the app boots.
 *
 * `navigator.language` used to be the fallback here and is deliberately gone.
 * In a WKWebView it answers from the app bundle's localised resources — this
 * app has none — so it is not a reading of the system setting, it just often
 * resembles one. The real reading happens in Rust and arrives a moment later.
 */
function initialLocale() {
  const saved = localStorage.getItem(STORAGE_KEY);
  return saved === 'tr' || saved === 'en' ? saved : 'en';
}

export const i18n = createI18n({
  // Composition API mode — required by Vuetify's vue-i18n adapter.
  legacy: false,
  locale: initialLocale(),
  fallbackLocale: 'en',
  /**
   * Vuetify's own strings live under `$vuetify`, merged in here.
   *
   * `createVueI18nAdapter` makes Vuetify resolve its internal labels through
   * this instance instead of its own locale store — so every one of them,
   * `$vuetify.dismiss` for a snackbar's close button through
   * `$vuetify.noDataText` for an empty table, became a lookup vue-i18n had no
   * answer for. A missing key is returned verbatim, and the button's
   * text-transform then shouted it: **$VUETIFY.DISMISS**.
   *
   * Taken from `vuetify/locale`, which ships both languages this app speaks,
   * rather than written out here — these are the library's strings, not the
   * app's, and the app's own files stay the only place its own copy lives.
   */
  messages: {
    tr: { ...tr, $vuetify: vuetifyTr },
    en: { ...en, $vuetify: vuetifyEn },
  },
});

/**
 * Load every language pack on this machine and register it.
 *
 * A pack is one JSON file in the app's config directory with the same shape as
 * `locales/en.js`. Adding a language is therefore a file somebody drops in,
 * not a source change and a rebuild — which is what "the app speaks N
 * languages" is supposed to mean, and what it did not mean while the language
 * set was a constant in three places.
 *
 * ## Merged over English, not used alone
 *
 * `fallbackLocale: 'en'` would already cover a missing key, but Vuetify's own
 * strings live under `$vuetify` and a pack has no reason to carry them. So each
 * pack is registered as English with the pack's own strings on top: an
 * untranslated screen is in English rather than showing raw keys, and the
 * library's labels are never the pack's problem.
 *
 * ## A broken pack is reported, not skipped
 *
 * A hand-edited file with a trailing comma that simply vanishes from the
 * picker is the worst failure this could have. `locale_packs` lists it with its
 * parse error and the settings pane says so; this function leaves it
 * unregistered, which is the only safe thing to do with a file that did not
 * parse.
 *
 * @returns {Promise<string[]>} the tags that were registered.
 */
export async function loadLocalePacks() {
  const { api } = await import('@/lib/ipc');
  let packs;
  try {
    packs = (await api.localePacks()) ?? [];
  } catch {
    return [];
  }

  const base = i18n.global.getLocaleMessage('en');
  const loaded = [];
  for (const pack of packs) {
    if (pack.broken) continue;
    try {
      const messages = await api.localePackRead(pack.tag);
      i18n.global.setLocaleMessage(pack.tag, deepMerge(base, messages));
      // `localePackRead` returns an untyped object — the contract cannot say
      // more about a file somebody hand-edited — so the two words are checked
      // rather than trusted, here as well as in `locale.rs`. Either side alone
      // would leave the other free to pass through whatever the file said.
      const declared = /** @type {Record<string, any>} */ (messages)?.language?.direction;
      if (declared === 'rtl' || declared === 'ltr') packDirections[pack.tag] = declared;
      else delete packDirections[pack.tag];
      loaded.push(pack.tag);
    } catch {
      // Listed as broken by the pane that lists it; nothing to add here.
    }
  }
  return loaded;
}

/**
 * Which packs declared a writing direction, by tag.
 *
 * ## Why a language may overrule the switch
 *
 * Layout direction was one global appearance flag applied to every locale at
 * once. That is right for the two languages this app ships — both left to
 * right — and the switch beside it exists so somebody can see the mirrored
 * layout. It is wrong the moment a pack is Arabic or Farsi, which is not a
 * hypothetical: of the five languages the nearest competitor ships, two are
 * right-to-left. A translator had no way to say so, so an Arabic pack rendered
 * left to right until the reader found a switch in Settings — and that switch
 * then mirrored English too, because it was one flag for everything.
 *
 * So the two have different standing rather than fighting. Direction is a
 * **fact about a language**: Arabic reads right to left whether or not anybody
 * prefers it. The switch is a **preference**, and it still decides for every
 * locale that has not stated a fact — the two built-in ones, and any pack whose
 * author said nothing.
 *
 * A plain object rather than a reactive one on purpose: `applyAppearance` reads
 * it while it is already re-running for another reason, and `setLocale` calls
 * that function. Nothing here needs to trigger a render of its own, and a
 * reactive source read inside a non-reactive apply pass is a subscription
 * nobody asked for.
 */
export const packDirections = {};

/** Plain objects merged deeply; anything else in the pack wins outright. */
function deepMerge(base, over) {
  if (!over || typeof over !== 'object' || Array.isArray(over)) return over ?? base;
  const out = { ...base };
  for (const [key, value] of Object.entries(over)) {
    out[key] =
      value && typeof value === 'object' && !Array.isArray(value)
        ? deepMerge(base?.[key] ?? {}, value)
        : value;
  }
  return out;
}

export async function setLocale(locale) {
  i18n.global.locale.value = locale;
  localStorage.setItem(STORAGE_KEY, locale);

  // The tray menu is built in Rust and cannot see localStorage, so the choice
  // has to reach preferences.json as well — and the menu has to be re-labelled,
  // or it keeps the old language until the next launch and reads as broken.
  //
  // The words go with it. Rust holds a fallback table for the two languages it
  // was born with, but it is only reached before the webview boots; from here
  // on the catalog below is what the tray says, which is what stops a third
  // language from being a change to `tray.rs`.
  //
  // Through the prefs store, which owns the file, so the copy the Settings page
  // reads changes with it. Deferred like `@/lib/ipc`, which the store imports.
  // Looking the store up here is safe: this module is *evaluated* before
  // `main.js` creates Pinia, but `setLocale` only runs once the app is mounted.
  // The `try` keeps the old contract that a failed write — or a test with no
  // Pinia — never stops the language changing.
  const [{ api }, { usePrefsStore }] = await Promise.all([
    import('@/lib/ipc'),
    import('@/stores/prefs'),
  ]);
  try {
    await usePrefsStore().set({ locale });
  } catch {
    // Applied on screen already; the next launch falls back to the cache.
  }
  await api.trayRelabel(trayLabels(i18n.global.t)).catch(() => {});
}

/**
 * Settle on the language Rust resolved: the stored choice, else this machine's.
 *
 * Called once at boot. Deliberately **not** `setLocale`: writing the answer
 * back would turn a detected language into a stored choice, and from then on
 * the app would keep opening in whatever the machine happened to be set to on
 * first run even after the user changed the machine. A guess must stay a guess
 * until somebody picks.
 *
 * The `localStorage` write is the exception, and it is a cache rather than a
 * decision — it is what stops the next launch from painting English for a
 * frame before the round trip lands.
 */
export async function syncLocale() {
  const { api } = await import('@/lib/ipc');
  const resolved = await api.localeGet().catch(() => null);

  // A pack tag is accepted as well as the two built-in languages: Rust's
  // `resolve` only ever answers a shipped one, but the stored preference may
  // be a pack, and localStorage is what paints the first frame.
  const known = i18n.global.availableLocales;
  if (resolved && known.includes(resolved)) {
    localStorage.setItem(STORAGE_KEY, resolved);
    if (i18n.global.locale.value !== resolved) i18n.global.locale.value = resolved;
  }

  // Sent even when the language did not change, and even when Rust answered
  // with something this build does not ship. The tray was drawn from the
  // fallback table during `setup()`, and handing it the real catalog now is
  // what makes that table a bootstrap detail rather than a second translation
  // of the app — including for a locale the fallback has never heard of.
  await api.trayRelabel(trayLabels(i18n.global.t)).catch(() => {});
}
