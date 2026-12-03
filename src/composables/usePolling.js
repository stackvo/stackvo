import { getCurrentScope, onScopeDispose } from 'vue';

/**
 * Run `fn` every `ms`, never twice at once.
 *
 * `setInterval` does not wait for an async callback, so a tick slower than the
 * interval overlaps the next one — two reads of the same cursor, two writes of
 * the same rows. Here a tick that comes due while the previous one is still
 * running is skipped.
 *
 * Nothing runs until `start()`. Stopped when the calling component (or effect
 * scope) goes away, so a poll cannot outlive what it was drawing.
 *
 * @param {() => any} fn
 * @param {number} ms
 * @param {{ pauseHidden?: boolean, immediate?: boolean }} [options]
 *   `pauseHidden` skips ticks while the window is hidden; `immediate` runs one
 *   tick as soon as `start()` is called.
 */
export function usePolling(fn, ms, { pauseHidden = false, immediate = false } = {}) {
  let timer = null;
  /** @type {Promise<void> | null} */
  let running = null;

  /**
   * One tick, unless one is already in flight — then that one is returned.
   * A failure is swallowed: a timer has no caller to report to, and the next
   * tick decides.
   */
  function tick() {
    if (running) return running;
    if (pauseHidden && document.hidden) return Promise.resolve();
    running = (async () => {
      try {
        await fn();
      } catch {
        /* the next tick decides */
      } finally {
        running = null;
      }
    })();
    return running;
  }

  function start() {
    stop();
    timer = setInterval(tick, ms);
    if (immediate) tick();
  }

  function stop() {
    if (timer) clearInterval(timer);
    timer = null;
  }

  if (getCurrentScope()) onScopeDispose(stop);

  return { start, stop, tick, isActive: () => timer !== null };
}
