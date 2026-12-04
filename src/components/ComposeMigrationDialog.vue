<script setup>
import { useI18n } from 'vue-i18n';

/**
 * Reviewing what a folder's own `docker-compose.yml` says before it is adopted
 * from it: the project fields, the `.env` changes, what could not be mapped.
 *
 * Markup only; the scan, the apply and the fields shown are `useAdoption`'s,
 * the same instance the unmanaged dialog's "read" button started.
 */
const props = defineProps({
  /** @type {import('vue').PropType<ReturnType<typeof import('@/composables/useAdoption').useAdoption>>} */
  adoption: { type: Object, required: true },
});

const { t } = useI18n();

const { migration, migrationFor, migrationBusy, migrationFields, applyMigration, closeMigration } =
  props.adoption;
</script>

<template>
  <!-- The compose review. A dialog rather than an inline expansion: it is a
       decision about two files at once — a manifest and the shared .env —
       and it deserves the whole of the reader's attention. -->
  <v-dialog :model-value="!!migration" max-width="760" @update:model-value="closeMigration">
    <v-card v-if="migration">
      <v-card-title class="d-flex align-center ga-2">
        <v-icon size="20">mdi-file-import-outline</v-icon>
        {{ t('migrate.title', { name: migrationFor }) }}
      </v-card-title>
      <v-card-subtitle class="text-caption pb-2">
        {{ migration.migration.source }}
      </v-card-subtitle>

      <v-divider />

      <v-card-text>
        <div class="section-head mb-2">{{ t('migrate.project') }}</div>
        <v-table density="compact">
          <tbody>
            <tr v-for="(value, key) in migrationFields" :key="key">
              <td class="text-medium-emphasis">{{ t(`migrate.field.${key}`) }}</td>
              <td class="mono">{{ value }}</td>
            </tr>
          </tbody>
        </v-table>

        <!-- The half no marker file can state, and the reason this exists. -->
        <template v-if="migration.env.changes.length">
          <div class="section-head mt-5 mb-2">{{ t('migrate.services') }}</div>
          <v-table density="compact">
            <tbody>
              <tr v-for="change in migration.env.changes" :key="change.key">
                <td>{{ change.subject }}</td>
                <td class="mono text-medium-emphasis">{{ change.from ?? '—' }}</td>
                <td class="mono">{{ change.to }}</td>
              </tr>
            </tbody>
          </v-table>
        </template>
        <div
          v-else-if="migration.migration.services.length"
          class="text-caption text-medium-emphasis mt-4"
        >
          {{ t('migrate.servicesAlready') }}
        </div>

        <!-- Named, not dropped: silently ignoring the one service the project
             actually needs looks finished and is not. -->
        <v-alert
          v-if="migration.migration.unmapped.length"
          type="warning"
          variant="tonal"
          class="mt-4"
        >
          <div class="text-caption font-weight-medium mb-1">{{ t('migrate.unmapped') }}</div>
          <div v-for="entry in migration.migration.unmapped" :key="entry" class="text-caption mono">
            {{ entry }}
          </div>
        </v-alert>

        <v-alert v-if="migration.alreadyManaged" type="info" variant="tonal" class="mt-4">
          <div class="text-caption">{{ t('migrate.alreadyManaged') }}</div>
        </v-alert>

        <v-expansion-panels variant="accordion" class="mt-4">
          <v-expansion-panel :title="t('migrate.evidence')">
            <v-expansion-panel-text>
              <div
                v-for="line in migration.migration.evidence"
                :key="line"
                class="text-caption mono"
              >
                {{ line }}
              </div>
            </v-expansion-panel-text>
          </v-expansion-panel>
          <v-expansion-panel :title="t('migrate.manifest')">
            <v-expansion-panel-text>
              <pre class="migrate-json">{{ JSON.stringify(migration.spec, null, 2) }}</pre>
            </v-expansion-panel-text>
          </v-expansion-panel>
        </v-expansion-panels>
      </v-card-text>

      <v-divider />

      <v-card-actions>
        <v-spacer />
        <v-btn variant="text" :disabled="migrationBusy" @click="closeMigration">
          {{ t('app.cancel') }}
        </v-btn>
        <v-btn color="primary" variant="flat" :loading="migrationBusy" @click="applyMigration">
          {{ t('migrate.apply') }}
        </v-btn>
      </v-card-actions>
    </v-card>
  </v-dialog>
</template>

<style scoped>
/* Names a block: the four in the migration review. */
.section-head {
  font-size: 13px;
  font-weight: 600;
  opacity: 0.82;
}

/* A version, a domain or a container path — places where 8.0 and 8.O differ. */
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}

/* The proposed manifest, scrolling in its own box rather than stretching the
   dialog to the height of whatever the compose file turned out to imply. */
.migrate-json {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 11.5px;
  line-height: 1.5;
  max-height: 260px;
  overflow: auto;
  margin: 0;
}
</style>
