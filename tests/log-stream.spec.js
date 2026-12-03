import { describe, it, expect, vi, beforeEach } from 'vitest';
import { mount, flushPromises } from '@vue/test-utils';
import { globalOptions } from './support/mount.js';

/**
 * A log stream closed while it was still opening.
 *
 * `openStream` awaits three subscriptions and then the open command. A pane
 * unmounted in between used to leave the late listeners attached and the
 * backend stream running, with nothing left that knew its id.
 */

globalThis.visualViewport = undefined;

const offs = [];
let finishOpen = null;
const calls = [];

vi.mock('@/lib/events', () => ({
  listenAll: async () => {
    const off = vi.fn();
    offs.push(off);
    return off;
  },
}));

vi.mock('@/lib/ipc', async () =>
  (await import('./support/ipc.js')).mockIpcReplies(
    { containerLogsOpen: () => new Promise((r) => (finishOpen = r)) },
    { calls, fallback: null }
  )
);

const { default: LogView } = await import('@/components/LogView.vue');

beforeEach(() => {
  offs.length = 0;
  calls.length = 0;
  finishOpen = null;
});

describe('a log stream closed mid-open', () => {
  it('closes the backend stream and every listener that arrives late', async () => {
    const wrapper = mount(LogView, {
      props: { container: 'stackvo-demo' },
      global: globalOptions({ pinia: true }),
    });
    await flushPromises();
    expect(finishOpen, 'the open was never asked for').toBeTypeOf('function');

    wrapper.unmount();
    finishOpen('stream-1');
    await flushPromises();

    expect(offs).toHaveLength(3);
    for (const off of offs) expect(off).toHaveBeenCalledTimes(1);
    expect(
      calls.filter(([n]) => n === 'containerLogsClose'),
      'the stream opened after the unmount was left running'
    ).toEqual([['containerLogsClose', 'stream-1']]);
  });
});
