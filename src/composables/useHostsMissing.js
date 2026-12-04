import { api, asList } from '@/lib/ipc';

/**
 * Which domains have no line in the hosts file.
 *
 * Two questions with two answers, and the difference is the one a prompt for
 * a password must respect: `core` is the two names the stack itself is
 * addressed through — what the requirements gate blocks on — and `all` is
 * every missing name anywhere, which the dashboard reports. A button opened
 * for the first must not write the second.
 *
 * Both resolve to a list, empty when the hosts file cannot be read.
 */
export function useHostsMissing() {
  const all = () =>
    api
      .hostsMissing()
      .then(asList)
      .catch(() => []);
  const core = () =>
    api
      .hostsMissingCore()
      .then(asList)
      .catch(() => []);
  return { all, core };
}
