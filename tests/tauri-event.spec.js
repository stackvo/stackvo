import { describe, it, expect, vi, beforeEach } from 'vitest';
import { mount, flushPromises } from '@vue/test-utils';
import { defineComponent, h } from 'vue';

/**
 * Subscriptions that resolve after the component that asked for them is gone.
 *
 * `listenAll` is async. A pane unmounted while it is in flight used to tear
 * down nothing — the handle had not arrived — and the listener that landed a
 * moment later stayed attached for the life of the window, calling back into a
 * component that no longer existed.
 */

/** Each `listenAll` call, with a way to resolve it and its unlisten spy. */
const pending = [];

vi.mock('@/lib/events', () => ({
  listenAll: (names, handler) =>
    new Promise((resolve) => {
      const off = vi.fn();
      pending.push({ names, handler, off, land: () => resolve(off) });
    }),
}));

const { createListeners, useTauriEvent } = await import('@/composables/useTauriEvent');

beforeEach(() => {
  pending.length = 0;
});

function host(subscribe) {
  return mount(
    defineComponent({
      setup() {
        subscribe(useTauriEvent());
        return () => h('div');
      },
    })
  );
}

describe('useTauriEvent', () => {
  it('drops a subscription that lands after the unmount', async () => {
    const wrapper = host((events) => events.on('octane:reloaded', () => {}));
    expect(pending).toHaveLength(1);

    wrapper.unmount();
    pending[0].land();
    await flushPromises();

    expect(pending[0].off, 'the late listener was left attached').toHaveBeenCalledTimes(1);
  });

  it('drops the ones that had landed, on unmount', async () => {
    const wrapper = host((events) => {
      events.on(['a', 'b'], () => {});
      events.on('c', () => {});
    });
    pending.forEach((p) => p.land());
    await flushPromises();
    expect(pending[0].names).toEqual(['a', 'b']);
    expect(pending[1].names).toEqual(['c']);

    wrapper.unmount();

    expect(pending[0].off).toHaveBeenCalledTimes(1);
    expect(pending[1].off).toHaveBeenCalledTimes(1);
  });
});

describe('createListeners', () => {
  it('lets one subscription go early, and only once', async () => {
    const group = createListeners();
    const promise = group.on('x', () => {});
    pending[0].land();
    const off = await promise;

    off();
    off();
    group.dispose();

    expect(pending[0].off).toHaveBeenCalledTimes(1);
  });

  it('hands back a harmless unsubscribe when disposed first', async () => {
    const group = createListeners();
    const promise = group.on('x', () => {});
    group.dispose();
    pending[0].land();
    const off = await promise;

    off();
    expect(group.isDisposed()).toBe(true);
    expect(pending[0].off).toHaveBeenCalledTimes(1);
  });
});
