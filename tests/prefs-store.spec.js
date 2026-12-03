import { describe, it, expect, vi, beforeEach } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';

/**
 * `preferences.json` has one owner.
 *
 * It had four: `usePreferences`, the appearance store, the favourites list and
 * the usage card each read the file themselves, so the boot read it twice and a
 * theme change left the copy the Settings page renders one write behind. What
 * matters is that the file is read once however many callers ask, and that a
 * write by any of them is what every other one sees next.
 */

const api = vi.hoisted(() => ({
  prefsGet: vi.fn(),
  prefsSet: vi.fn(),
  systemAccent: vi.fn(),
}));

vi.mock('@/lib/ipc', async () => (await import('./support/ipc.js')).mockIpc(api));
vi.mock('@/lib/appearance', async (importOriginal) => ({
  ...(await importOriginal()),
  applyAppearance: vi.fn(),
}));
vi.mock('@tauri-apps/plugin-autostart', () => ({
  isEnabled: async () => false,
  enable: vi.fn(),
  disable: vi.fn(),
}));

const { usePrefsStore } = await import('@/stores/prefs');
const { useAppearanceStore } = await import('@/stores/appearance');
const { usePreferences } = await import('@/composables/usePreferences');
const { useFavourites } = await import('@/composables/useFavourites');

let file;

beforeEach(() => {
  vi.clearAllMocks();
  setActivePinia(createPinia());
  file = { locale: 'tr', favourites: ['shop'], appearance: { theme: 'light' } };
  api.prefsGet.mockImplementation(async () => ({ ...file }));
  api.prefsSet.mockImplementation(async (patch) => {
    file = { ...file, ...patch };
    return { ...file };
  });
  api.systemAccent.mockResolvedValue(null);
});

describe('the prefs store', () => {
  it('reads the file once for the boot, whoever asks', async () => {
    // What App.vue does: the appearance first, then the shell's own copy.
    await useAppearanceStore().load();
    await usePreferences().load();
    await useFavourites().load();

    expect(api.prefsGet).toHaveBeenCalledTimes(1);
    expect(usePreferences().prefs.value.locale).toBe('tr');
  });

  it('shares one read between callers that ask at the same time', async () => {
    const store = usePrefsStore();
    await Promise.all([store.load(), store.load()]);
    expect(api.prefsGet).toHaveBeenCalledTimes(1);
  });

  it('shows a write by the appearance store in the copy the Settings page reads', async () => {
    const preferences = usePreferences();
    await preferences.load();

    await useAppearanceStore().set({ theme: 'dark' });

    expect(preferences.prefs.value.appearance.theme).toBe('dark');
    expect(preferences.prefs.value.locale, 'the rest of the file is kept').toBe('tr');
  });

  it('tries again after a failed read rather than remembering the failure', async () => {
    api.prefsGet.mockRejectedValueOnce(new Error('gone'));
    const store = usePrefsStore();

    expect(await store.load()).toEqual({});
    expect((await store.load()).locale).toBe('tr');
    expect(api.prefsGet).toHaveBeenCalledTimes(2);
  });

  it('re-reads on request, for the pane that shows keys Rust also writes', async () => {
    const store = usePrefsStore();
    await store.load();
    file = { ...file, closeBehaviour: 'tray' };

    await store.reload();

    expect(store.prefs.closeBehaviour).toBe('tray');
    expect(api.prefsGet).toHaveBeenCalledTimes(2);
  });
});
