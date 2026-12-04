import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { mount } from '@vue/test-utils';
import { defineComponent, h } from 'vue';

/**
 * A poll whose tick can take longer than its interval.
 *
 * `setInterval` does not wait for an async callback. The dump view's 1 s tick
 * awaited one request per followed project, and a slow one overlapped the next
 * tick: both read the same cursor and both prepended the same events.
 */

const { usePolling } = await import('@/composables/usePolling');

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  vi.useRealTimers();
  Object.defineProperty(document, 'hidden', { value: false, configurable: true });
});

/** A tick that stays in flight until the test lets it finish. */
function slowTick() {
  const finishers = [];
  const fn = vi.fn(() => new Promise((resolve) => finishers.push(resolve)));
  return { fn, finishAll: () => finishers.splice(0).forEach((f) => f()) };
}

describe('usePolling', () => {
  it('skips a tick while the previous one is still running', async () => {
    const { fn, finishAll } = slowTick();
    const poll = usePolling(fn, 1000);
    poll.start();

    await vi.advanceTimersByTimeAsync(3500);
    expect(fn, 'a slow tick overlapped the next interval').toHaveBeenCalledTimes(1);

    finishAll();
    await vi.advanceTimersByTimeAsync(1000);
    expect(fn).toHaveBeenCalledTimes(2);
    poll.stop();
  });

  it('hands a direct tick the one already in flight', async () => {
    const { fn, finishAll } = slowTick();
    const poll = usePolling(fn, 1000, { immediate: true });
    poll.start();

    const shared = poll.tick();
    expect(fn).toHaveBeenCalledTimes(1);
    finishAll();
    await shared;
    poll.stop();
  });

  it('runs straight away only when asked', async () => {
    const lazy = vi.fn();
    const eager = vi.fn();
    const a = usePolling(lazy, 1000);
    const b = usePolling(eager, 1000, { immediate: true });
    a.start();
    b.start();

    expect(lazy).not.toHaveBeenCalled();
    expect(eager).toHaveBeenCalledTimes(1);
    a.stop();
    b.stop();
  });

  it('waits while the window is hidden, if asked', async () => {
    const fn = vi.fn();
    const poll = usePolling(fn, 1000, { pauseHidden: true });
    poll.start();

    Object.defineProperty(document, 'hidden', { value: true, configurable: true });
    await vi.advanceTimersByTimeAsync(3000);
    expect(fn).not.toHaveBeenCalled();

    Object.defineProperty(document, 'hidden', { value: false, configurable: true });
    await vi.advanceTimersByTimeAsync(1000);
    expect(fn).toHaveBeenCalledTimes(1);
    poll.stop();
  });

  it('survives a tick that throws', async () => {
    const fn = vi.fn(async () => {
      throw new Error('down');
    });
    const poll = usePolling(fn, 1000);
    poll.start();

    await vi.advanceTimersByTimeAsync(2000);
    expect(fn).toHaveBeenCalledTimes(2);
    poll.stop();
  });

  it('stops with the component that started it', async () => {
    const fn = vi.fn();
    const wrapper = mount(
      defineComponent({
        setup() {
          usePolling(fn, 1000).start();
          return () => h('div');
        },
      })
    );

    await vi.advanceTimersByTimeAsync(1000);
    expect(fn).toHaveBeenCalledTimes(1);

    wrapper.unmount();
    await vi.advanceTimersByTimeAsync(5000);
    expect(fn, 'the poll outlived its component').toHaveBeenCalledTimes(1);
  });
});
