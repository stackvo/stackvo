<script setup>
import { useI18n } from 'vue-i18n';
import { bytes } from '@/lib/format';

/**
 * The service sheet's database section: dump and restore to a file, named
 * snapshots, and moving the data into another instance.
 *
 * Markup only; the state is the sheet's `useDbBackup` instance. Each half shows
 * itself only where it applies — backup for the engines with a dump tool, the
 * move where there is another instance to move to.
 */
const props = defineProps({
  service: { type: Object, required: true },
  /** @type {import('vue').PropType<ReturnType<typeof import('@/composables/useDbBackup').useDbBackup>>} */
  backup: { type: Object, required: true },
});

const { t } = useI18n();

const {
  dbTarget,
  dbBusy,
  dbLine,
  dbResult,
  snapshotName,
  snapshotBusy,
  serviceSnapshots,
  moveTarget,
  movePlan,
  moveBusy,
  moveTargets,
  dumpDatabase,
  restoreDatabase,
  takeSnapshot,
  restoreSnapshot,
  deleteSnapshot,
  planMove,
  applyMove,
} = props.backup;
</script>

<template>
  <!-- Backup --------------------------------------------------------- -->
  <!-- Only for the four engines with a dump tool in their image; every
       other service row is unchanged. -->
  <template v-if="dbTarget">
    <div class="sheet-group">{{ t('db.title') }}</div>

    <div class="text-caption text-medium-emphasis mb-2">
      {{ dbTarget.database ? t('db.subtitle', { db: dbTarget.database }) : t('db.subtitleAll') }}
    </div>

    <div v-if="!service.running" class="text-caption text-warning mb-2">
      {{ t('db.notRunning') }}
    </div>

    <div class="d-flex ga-2 flex-wrap">
      <v-btn
        size="small"
        variant="tonal"
        prepend-icon="mdi-database-export"
        :loading="dbBusy === 'dump'"
        :disabled="!service.running || !!dbBusy"
        @click="dumpDatabase"
      >
        {{ t('db.dump') }}
      </v-btn>
      <v-btn
        size="small"
        variant="tonal"
        color="warning"
        prepend-icon="mdi-database-import"
        :loading="dbBusy === 'restore'"
        :disabled="!service.running || !!dbBusy"
        @click="restoreDatabase"
      >
        {{ t('db.restore') }}
      </v-btn>
    </div>

    <!-- The tools report to stderr; the last line is the useful one. -->
    <div v-if="dbLine" class="text-caption text-medium-emphasis mt-2 mono">{{ dbLine }}</div>
    <div v-if="dbResult" class="text-caption text-success mt-2">{{ dbResult }}</div>

    <!-- Snapshots ---------------------------------------------------- -->
    <div class="sheet-group">{{ t('snapshots.title') }}</div>
    <div class="text-caption text-medium-emphasis mb-2">{{ t('snapshots.subtitle') }}</div>

    <div class="d-flex ga-2 align-start">
      <v-text-field
        v-model="snapshotName"
        :label="t('snapshots.name')"
        density="compact"
        variant="outlined"
        hide-details
        :disabled="!service.running || !!snapshotBusy"
        @keyup.enter="takeSnapshot"
      />
      <v-btn
        size="small"
        variant="tonal"
        prepend-icon="mdi-camera-outline"
        :loading="snapshotBusy === 'take'"
        :disabled="!service.running || !snapshotName.trim() || !!snapshotBusy"
        @click="takeSnapshot"
      >
        {{ t('snapshots.take') }}
      </v-btn>
    </div>

    <div v-if="!serviceSnapshots.length" class="text-caption text-medium-emphasis mt-3">
      {{ t('snapshots.none') }}
    </div>

    <v-list v-else density="compact" class="bg-transparent mt-2">
      <v-list-item v-for="snap in serviceSnapshots" :key="snap.name" class="px-0">
        <template #prepend>
          <!-- A scheduled copy is marked, because it is the only kind
               retention deletes on its own. -->
          <v-icon
            :icon="snap.automatic ? 'mdi-clock-outline' : 'mdi-camera-outline'"
            class="mr-3"
          />
        </template>
        <v-list-item-title class="text-body-2 mono">{{ snap.name }}</v-list-item-title>
        <v-list-item-subtitle class="text-caption">
          {{ snap.takenAt }} · {{ bytes(snap.bytes) }}
          <span v-if="snap.automatic"> · {{ t('snapshots.automatic') }}</span>
        </v-list-item-subtitle>
        <template #append>
          <v-btn
            size="small"
            variant="text"
            color="warning"
            :loading="snapshotBusy === snap.name"
            :disabled="!service.running || !!snapshotBusy"
            @click="restoreSnapshot(snap)"
          >
            {{ t('snapshots.restore') }}
          </v-btn>
          <v-btn
            icon
            size="x-small"
            variant="text"
            :aria-label="t('snapshots.delete')"
            :disabled="!!snapshotBusy"
            @click="deleteSnapshot(snap)"
          >
            <v-icon>mdi-delete-outline</v-icon>
            <v-tooltip activator="parent">{{ t('snapshots.delete') }}</v-tooltip>
          </v-btn>
        </template>
      </v-list-item>
    </v-list>
  </template>

  <!-- Moving data into another instance ------------------------ -->
  <template v-if="moveTargets.length">
    <div class="sheet-group">{{ t('dbMove.title') }}</div>
    <p class="text-caption text-medium-emphasis mb-2">{{ t('dbMove.explain') }}</p>

    <div class="d-flex align-center ga-2 mb-2">
      <v-select
        v-model="moveTarget"
        :items="moveTargets"
        :label="t('dbMove.target')"
        density="compact"
        variant="outlined"
        hide-details
        style="max-width: 260px"
        @update:model-value="planMove"
      />
      <v-btn
        size="small"
        color="warning"
        variant="flat"
        :disabled="!movePlan?.possible || moveBusy"
        :loading="moveBusy"
        @click="applyMove"
      >
        {{ t('dbMove.move') }}
      </v-btn>
    </div>

    <!-- The refusal and the warnings, before the button is worth pressing.
         A pair that cannot work says so with its reason rather than being
         absent from the list. -->
    <v-alert
      v-if="movePlan && !movePlan.possible"
      type="error"
      variant="tonal"
      density="compact"
      class="mb-2"
    >
      <div class="text-caption">{{ movePlan.refused }}</div>
    </v-alert>
    <v-alert
      v-else-if="movePlan?.warnings?.length"
      type="warning"
      variant="tonal"
      density="compact"
      class="mb-2"
    >
      <div v-for="(note, i) in movePlan.warnings" :key="i" class="text-caption">
        {{ note }}
      </div>
    </v-alert>
  </template>
</template>

<style scoped>
/* A snapshot name and the dump's progress line, in the sheet's monospace —
   the same local copy `ServiceDetailSheet` keeps, for the same reason: the
   shared `.mono` is scoped under `.settings-scroll`, which this is not inside. */
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  overflow-wrap: anywhere;
}
</style>
