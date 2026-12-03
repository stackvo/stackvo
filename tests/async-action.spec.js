import { describe, it, expect } from 'vitest';

/**
 * The busy flag and error line around one async action, in one place instead
 * of sixty copies of the same try/finally.
 */

const { useAsyncAction } = await import('@/composables/useAsyncAction');

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe('useAsyncAction', () => {
  it('is busy while running and hands back the result', async () => {
    const { run, busy, busyKey, error } = useAsyncAction();
    const d = deferred();

    const result = run(() => d.promise);
    expect(busy.value).toBe(true);
    expect(busyKey.value).toBe(true);

    d.resolve(42);
    expect(await result).toBe(42);
    expect(busy.value).toBe(false);
    expect(error.value).toBe(null);
  });

  it('keeps the failure, stops spinning, and clears it on the next run', async () => {
    const { run, busy, error } = useAsyncAction();
    const refusal = { code: 'DOCKER_UNAVAILABLE' };

    expect(
      await run(async () => {
        throw refusal;
      })
    ).toBe(undefined);
    expect(error.value).toEqual(refusal);
    expect(busy.value).toBe(false);

    const d = deferred();
    const next = run(() => d.promise);
    expect(error.value).toBe(null);
    d.resolve();
    await next;
  });

  it('says which action is running', async () => {
    const { run, busyKey } = useAsyncAction();
    const d = deferred();

    const saving = run(() => d.promise, 'save');
    expect(busyKey.value).toBe('save');
    d.resolve();
    await saving;
    expect(busyKey.value).toBe(null);
  });

  it('does not switch off a newer run when an older one finishes', async () => {
    const { run, busyKey } = useAsyncAction();
    const older = deferred();
    const newer = deferred();

    const first = run(() => older.promise, 'load');
    const second = run(() => newer.promise, 'save');

    older.resolve();
    await first;
    expect(busyKey.value, 'the older run cleared the newer spinner').toBe('save');

    newer.resolve();
    await second;
    expect(busyKey.value).toBe(null);
  });
});
