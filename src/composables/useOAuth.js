import { ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * The OAuth callback URLs a project should register with each provider, for
 * one callback path.
 *
 * Lifted out of `OAuthPane.vue`.
 */
export function useOAuth(name) {
  const path = ref('/auth/callback');
  const result = ref(null);
  const error = ref(null);

  async function load() {
    error.value = null;
    try {
      result.value = await api.oauthCallbacks(name.value, path.value);
    } catch (e) {
      // A refused path is the common case while typing one, so the previous
      // answer stays on screen rather than blanking under the field.
      error.value = e;
    }
  }

  return { path, result, error, load };
}
