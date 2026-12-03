import { readonly, ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * Which help topic the user has asked for, if any.
 *
 * Module-level rather than per-component: the button that asks is inside a card
 * halfway down a tab, and whatever ends up showing the answer is not its child.
 * One ref both can see is the whole of the wiring — the alternative is an event
 * threaded up through every pane between them.
 *
 * Nothing reads `topic` yet. The buttons and their topics land first so that
 * every card has one and the map is complete; the viewer is the next step, and
 * it needs exactly this ref.
 */
const topic = ref(null);

export function useHelp() {
  return {
    topic: readonly(topic),
    openHelp: (next) => {
      topic.value = next;
    },
    closeHelp: () => {
      topic.value = null;
    },
    /**
     * A topic's document, read from disk on every open so a corrected
     * sentence reaches the reader without a release. Rejects with
     * `NETWORK_ERROR` when it has never been fetched and there is no network.
     */
    readDoc: (next, locale) => api.helpDoc(next, locale),
  };
}
