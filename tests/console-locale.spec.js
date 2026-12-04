import { describe, it, expect, vi } from 'vitest';
import { mount } from '@vue/test-utils';
import { createPinia, setActivePinia } from 'pinia';
import { globalOptions } from './support/mount.js';

/**
 * The console panels can be pinned to a language of their own.
 *
 * Worth a test rather than a look: the wiring is a locale passed per `t()` call,
 * which fails silently — a wrong argument position leaves every string in the
 * interface language and the setting simply does nothing visible.
 */

globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
globalThis.visualViewport = undefined;

vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }));
vi.mock('@/lib/ipc', async () =>
  (await import('./support/ipc.js')).mockIpcReplies({}, { fallback: null })
);

const { default: LogView } = await import('@/components/LogView.vue');
const { useAppearanceStore } = await import('@/stores/appearance');
const { i18n } = await import('@/i18n');

function mountPanel() {
  const pinia = createPinia();
  setActivePinia(pinia);
  return {
    store: useAppearanceStore(),
    wrapper: mount(LogView, {
      props: { container: 'stackvo-demo' },
      global: globalOptions({ pinia }),
    }),
  };
}

describe('console language', () => {
  it('follows the interface by default and pins when asked', async () => {
    i18n.global.locale.value = 'tr';
    const { store, wrapper } = mountPanel();
    await wrapper.vm.$nextTick();
    const text = () => wrapper.text();

    const turkish = i18n.global.t('logs.waiting', {}, { locale: 'tr' });
    const english = i18n.global.t('logs.waiting', {}, { locale: 'en' });
    // The fixture is only meaningful if the two locales actually differ.
    expect(turkish).not.toBe(english);

    expect(text()).toContain(turkish);

    store.value = { ...store.value, consoleLocale: 'en' };
    await wrapper.vm.$nextTick();

    expect(text()).toContain(english);
    expect(text()).not.toContain(turkish);
  });
});
