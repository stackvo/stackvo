<script setup>
import { watch } from 'vue';
import { useI18n } from 'vue-i18n';

/**
 * The inbox tab of the service sheet: the catcher's messages, newest first, a
 * body fetched when one is opened, and the whole-inbox clear.
 *
 * Markup only; the state is the sheet's `useMailbox` instance, handed in whole
 * because the tab's count chip reads the same status.
 */
const props = defineProps({
  /** The mail catcher's service row. */
  service: { type: Object, required: true },
  /** @type {import('vue').PropType<ReturnType<typeof import('@/composables/useMailbox').useMailbox>>} */
  mailbox: { type: Object, required: true },
});

const { t } = useI18n();

const { status, messages, loading, selected, body, load, readMessage, clear } = props.mailbox;

// Fetched when a message is opened, not with the list: a body per row would be
// fifty requests to render a screen showing subjects.
watch(selected, (id) => readMessage(id));

const clearMail = () => clear(() => load());
</script>

<template>
  <div v-if="!service.running" class="text-caption text-medium-emphasis">
    {{ t('mail.notRunning') }}
  </div>

  <!-- Up but not answering renders as an empty inbox otherwise, which
       reads as "no mail" rather than "could not ask". -->
  <v-alert v-else-if="status?.error" type="warning" variant="tonal">
    <div class="text-caption">{{ status.error }}</div>
  </v-alert>

  <template v-else>
    <div class="d-flex align-center ga-2 mb-3">
      <span class="text-caption text-medium-emphasis">
        {{ t('mail.count', { n: status?.total ?? 0 }) }}
      </span>
      <v-spacer />
      <v-btn
        size="x-small"
        variant="text"
        icon="mdi-refresh"
        :aria-label="t('app.refresh')"
        :loading="loading"
        @click="load()"
      />
      <v-btn
        size="small"
        variant="text"
        color="error"
        prepend-icon="mdi-delete-sweep-outline"
        :disabled="!messages.length"
        @click="clearMail"
      >
        {{ t('mail.clear') }}
      </v-btn>
    </div>

    <div v-if="!messages.length" class="text-caption text-medium-emphasis">
      {{ t('mail.empty') }}
    </div>

    <v-expansion-panels v-model="selected" variant="accordion">
      <v-expansion-panel v-for="m in messages" :key="m.id" :value="m.id">
        <v-expansion-panel-title>
          <div class="mail-row">
            <span class="mail-subject">{{ m.subject || t('mail.noSubject') }}</span>
            <span class="mail-meta">{{ m.from }} → {{ m.to.join(', ') }}</span>
            <span v-if="m.snippet" class="mail-meta">{{ m.snippet }}</span>
          </div>
        </v-expansion-panel-title>
        <v-expansion-panel-text>
          <div v-if="m.date" class="text-caption text-medium-emphasis mb-2">{{ m.date }}</div>
          <!-- The HTML part is shown as source, never rendered: a captured
               message is untrusted input, and injecting it into this
               document would give any application under test a script tag
               inside the app that manages the whole stack. -->
          <pre v-if="body?.html" class="mail-body">{{ body.html }}</pre>
          <pre v-else-if="body?.text" class="mail-body">{{ body.text }}</pre>
          <div v-else class="text-caption text-medium-emphasis">{{ t('app.loading') }}</div>
        </v-expansion-panel-text>
      </v-expansion-panel>
    </v-expansion-panels>
  </template>
</template>

<style scoped>
/* Subject on its own line above the addresses: a captured message is usually
   from one no-reply address to one developer, so the subject is the only part
   that distinguishes two rows. */
.mail-row {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.mail-subject {
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.mail-meta {
  font-size: 12px;
  opacity: 0.7;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* Shown as source, never rendered — see the template. Wrapped rather than
   scrolled sideways: an HTML mail is one very long line. */
.mail-body {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 12px;
  white-space: pre-wrap;
  word-break: break-word;
  max-height: 420px;
  overflow-y: auto;
  margin: 0;
}
</style>
