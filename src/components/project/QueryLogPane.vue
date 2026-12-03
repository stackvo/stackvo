<script setup>
import { onMounted, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { useQueryLog } from '@/composables/useQueryLog';
import ErrorAlert from '@/components/ErrorAlert.vue';
import PaneHeader from '@/components/PaneHeader.vue';

/**
 * What the database was asked while you were looking, and what it was asked
 * three hundred times.
 *
 * The largest product gap this stack had. Three competitors sell this
 * and none of them do it without an agent; MySQL and MariaDB have had a
 * collector all along, and it is switchable at runtime from the connection this
 * app already has.
 *
 * ## The pane is a session, not a feed
 *
 * Recording is off, you turn it on, you reload the page you are investigating,
 * you look, you turn it off. That shape is the whole design: the general log is
 * unsampled and costs write throughput on every statement, so leaving it on is
 * not a smaller version of this feature — it is a different and worse one. The
 * switch says so, and stopping clears what was collected.
 *
 * ## Repeats first, statements second
 *
 * The list of every statement is the evidence; the repeated shapes are the
 * finding. A pane that led with four hundred rows of SQL would be a log viewer,
 * and the question people actually have is "what is this page doing twice".
 */
const { t } = useI18n();

const {
  usable,
  service,
  busy,
  error,
  recording,
  repeats,
  entries,
  load,
  loadTargets,
  toggle,
  clear,
} = useQueryLog();

// The first usable target, so the pane opens on something rather than on an
// empty select somebody has to discover.
onMounted(loadTargets);

watch(
  usable,
  (list) => {
    if (!service.value && list.length) {
      service.value = list[0].service;
      load();
    }
  },
  { immediate: true }
);
watch(service, load);
</script>

<template>
  <v-card variant="flat" class="pane">
    <PaneHeader
      help="project-query-log"
      icon="mdi-database-search"
      :title="t('queryLog.title')"
      :description="t('queryLog.explain')"
    />

    <ErrorAlert v-if="error" :error="error" class="mb-4" />

    <!-- Nothing this can attach to. Said plainly rather than shown as an empty
         control: the project may simply not use a SQL database. -->
    <v-alert v-if="!usable.length" type="info" variant="tonal">
      <div class="text-caption">{{ t('queryLog.noTarget') }}</div>
    </v-alert>

    <template v-else>
      <v-select
        v-if="usable.length > 1"
        v-model="service"
        :items="usable.map((target) => ({ value: target.service, title: target.service }))"
        :label="t('queryLog.database')"
        density="compact"
        prepend-inner-icon="mdi-database"
        class="mb-2"
      />

      <div class="d-flex align-center ga-3 flex-wrap">
        <v-switch
          :model-value="recording"
          :loading="busy"
          :disabled="busy"
          color="primary"
          density="compact"
          hide-details
          :label="t('queryLog.record')"
          @update:model-value="toggle($event)"
        />
        <!-- Shown for every database now. Postgres was excluded here because
             its log belongs to the server and this app must not rewrite it —
             true, and it was the wrong conclusion: "cannot delete" is not
             "cannot start again". Clearing writes a watermark into the log and
             the reader stops at it, so the button does on Postgres exactly what
             the person pressing it means. -->
        <v-btn
          v-if="recording"
          size="small"
          variant="tonal"
          prepend-icon="mdi-broom"
          :disabled="busy"
          @click="clear"
        >
          {{ t('queryLog.clear') }}
        </v-btn>
        <v-btn
          v-if="recording"
          size="small"
          variant="text"
          prepend-icon="mdi-refresh"
          :disabled="busy"
          @click="load"
        >
          {{ t('app.refresh') }}
        </v-btn>
      </div>

      <!-- Said while it is on, not once in the docs: the cost is real and the
           failure mode is forgetting. -->
      <v-alert v-if="recording" type="warning" variant="tonal" class="mt-3">
        <div class="text-caption">{{ t('queryLog.cost') }}</div>
        <!-- The one cost that is not the same on all four. MySQL and Mongo
             collect into something this app truncates or drops; Postgres writes
             every statement into the server's own log file, and no button here
             takes it back out. Said where the switch is rather than in a
             document nobody reads at the moment it matters. -->
        <div v-if="service === 'postgres'" class="text-caption mt-2">
          {{ t('queryLog.costPostgres') }}
        </div>
      </v-alert>

      <div v-else class="text-caption text-medium-emphasis mt-3">
        {{ t('queryLog.howTo') }}
      </div>

      <template v-if="recording">
        <!-- The finding, above the evidence. -->
        <div class="section-head mt-4 mb-1">{{ t('queryLog.repeats') }}</div>

        <div v-if="!repeats.length" class="text-caption text-medium-emphasis">
          {{ entries.length ? t('queryLog.noRepeats') : t('queryLog.nothingYet') }}
        </div>

        <div v-for="repeat in repeats" :key="repeat.shape" class="repeat">
          <div class="d-flex align-center ga-2">
            <v-chip size="x-small" color="warning" variant="tonal">×{{ repeat.count }}</v-chip>
            <code class="repeat-shape">{{ repeat.shape }}</code>
          </div>
          <div class="text-caption text-medium-emphasis mt-1">
            {{ t('queryLog.example') }} <code>{{ repeat.example }}</code>
          </div>
        </div>

        <div class="section-head mt-4 mb-1">
          {{ t('queryLog.statements', { count: entries.length }) }}
        </div>
        <div class="entries">
          <div v-for="(entry, i) in entries" :key="i" class="entry">
            <span class="entry-at">{{ entry.at }}</span>
            <!-- WCAG 3.1.2, undetermined: a statement carries its literals,
                 which are the application's own data in whatever language it
                 wrote them. The keywords are technical terms and exempt; the
                 row that came back is not. -->
            <code class="entry-sql" lang="">{{ entry.sql }}</code>
          </div>
        </div>
      </template>
    </template>
  </v-card>
</template>

<style scoped>
.repeat {
  padding: 8px 0;
  border-bottom: 1px solid rgb(var(--v-border-color), var(--v-border-opacity));
}

.repeat-shape {
  font-size: 0.8rem;
  word-break: break-all;
}

/* Bounded and scrolled rather than let to run off the page: `PageLayout` is a
   fixed-height flex column, so an unbounded child is compressed instead —
   `page-scroll.spec.js` is the guard that class of bug earned. */
.entries {
  max-height: 320px;
  overflow-y: auto;
}

.entry {
  display: flex;
  gap: 8px;
  padding: 3px 0;
  font-size: 0.75rem;
}

.entry-at {
  flex: 0 0 auto;
  color: rgb(var(--v-theme-on-surface-variant));
  opacity: 0.7;
}

.entry-sql {
  word-break: break-all;
}
</style>
