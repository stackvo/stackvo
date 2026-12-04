import { vi } from 'vitest';

/**
 * The `@/lib/ipc` mock, built in one place.
 *
 * Usage — `vi.mock` is hoisted above every import, so the factory reaches this
 * file through a dynamic import rather than a static one:
 *
 *   vi.mock('@/lib/ipc', async () => (await import('./support/ipc.js')).mockIpc({ projectsList: vi.fn() }));
 *   vi.mock('@/lib/ipc', async () => (await import('./support/ipc.js')).mockIpcReplies(replies, { calls }));
 *
 * `vi.doMock` is not hoisted, so a spec that mocks inside a test can import
 * `mockIpc` statically and pass `() => mockIpc(...)`.
 *
 * Why it exists: 63 specs each wrote their own copy, and every copy stubbed
 * `StackvoError` as `class extends Error {}`. That class drops `code`, `hint`
 * and `hintKey` — the fields src/lib/ipc.js says the real one carries and
 * callers branch on — so a spec reading `err.code` ran against a fake that
 * could not hold one. Here `StackvoError` and `asList` are the real exports,
 * taken with `vi.importActual`. That loads `@tauri-apps/api/core` but never
 * calls `invoke`; `api` and `call` are the only parts that would reach it,
 * and those are the parts a spec replaces.
 */
export async function mockIpc(api = {}) {
  const { StackvoError, asList } = await vi.importActual('@/lib/ipc');
  return { StackvoError, asList, call: vi.fn(), api, default: api };
}

/**
 * An `api` that answers every method from a table keyed by method name.
 *
 * - each call is recorded as `[name, ...args]` in `options.calls`, when given;
 * - a reply that is an `Error` rejects with it;
 * - a reply that is a function is called with the arguments and its result
 *   resolved — so `() => Promise.reject(...)` rejects only when called, and a
 *   test can hold a call open with `() => new Promise(...)`;
 * - anything else resolves as-is, and a missing reply resolves `fallback`
 *   (`options.fallback`, `undefined` unless the spec says otherwise).
 *
 * The table is read at call time, so a spec can reassign entries per test.
 */
export function replyApi(replies, { calls, fallback } = {}) {
  return new Proxy(
    {},
    {
      get:
        (_t, name) =>
        (...args) => {
          calls?.push([String(name), ...args]);
          const reply = replies[name];
          if (reply instanceof Error) return Promise.reject(reply);
          if (typeof reply === 'function') return Promise.resolve(reply(...args));
          return Promise.resolve(reply === undefined ? fallback : reply);
        },
    }
  );
}

/** `mockIpc(replyApi(replies, options))` — the shape most specs want. */
export function mockIpcReplies(replies, options) {
  return mockIpc(replyApi(replies, options));
}
