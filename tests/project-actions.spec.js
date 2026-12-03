import { describe, it, expect, vi, beforeEach } from 'vitest';
import { setActivePinia, createPinia } from 'pinia';
import { ref } from 'vue';

/**
 * Acting on a project, shared by the shell, the list, the detail page and the
 * remedies. The busy flag is the part with rules: left up on success for the
 * finished event to clear, taken down on a refusal because no event is coming.
 */

const calls = [];
const replies = {};

vi.mock('@/lib/ipc', async () =>
  (await import('./support/ipc.js')).mockIpcReplies(replies, { calls })
);

const { useProjectActions } = await import('@/composables/useProjectActions');
const { useOperationsStore } = await import('@/stores/operations');

beforeEach(() => {
  setActivePinia(createPinia());
  calls.length = 0;
  for (const key of Object.keys(replies)) delete replies[key];
});

describe('useProjectActions', () => {
  it('leaves the flag for the finished event when the command is accepted', async () => {
    const { act, error } = useProjectActions();
    const ops = useOperationsStore();

    expect(await act('shop', async (name) => expect(ops.isBusy(name)).toBe(true))).toBe(true);
    expect(ops.isBusy('shop')).toBe(true);
    expect(error.value).toBe(null);
  });

  it('clears the flag and reports into the caller’s own ref on a refusal', async () => {
    const pageError = ref('stale');
    const { act } = useProjectActions(pageError);
    const ops = useOperationsStore();
    const refusal = { code: 'DOCKER_UNAVAILABLE' };

    const ok = await act('shop', async () => {
      throw refusal;
    });

    expect(ok).toBe(false);
    expect(pageError.value).toEqual(refusal);
    expect(ops.isBusy('shop')).toBe(false);
  });

  it('reports a failed follow-up as well', async () => {
    const { act, error } = useProjectActions();
    const boom = new Error('reload failed');

    await act('shop', async () => {}, {
      after: async () => {
        throw boom;
      },
    });

    expect(error.value).toBe(boom);
    expect(useOperationsStore().isBusy('shop')).toBe(false);
  });

  it('clears the flag itself for a command that reports under another subject', async () => {
    const { act } = useProjectActions();
    const ops = useOperationsStore();

    await act('shop', async () => {}, { settle: true });
    expect(ops.isBusy('shop')).toBe(false);
  });

  it('opens the chosen terminal on the project’s container', async () => {
    const { openTerminal } = useProjectActions();
    await openTerminal({ name: 'shop', containerName: 'stackvo-shop' });

    expect(calls).toEqual([['terminalOpenExternal', { kind: 'container', name: 'stackvo-shop' }]]);
  });
});
