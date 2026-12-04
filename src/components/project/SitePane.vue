<script setup>
import { toRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { useSite } from '@/composables/useSite';
import ErrorAlert from '@/components/ErrorAlert.vue';
import PaneHeader from '@/components/PaneHeader.vue';

/**
 * Three per-project settings that reach the container through this app's own
 * layers rather than through the manifest.
 *
 * They share a pane because they share a file and a moment: somebody setting up
 * one project sets all three at once, and three panes would be three places to
 * look for the same `.stackvo/site.json`.
 *
 * ## Why each switch can be unavailable, and says so
 *
 * A directory listing is a **server** directive, and Apache and Swoole have no
 * configuration file for one — Apache is configured by `sed` inside its own
 * Dockerfile. Forwarding an SSH agent needs an agent to forward. In both cases
 * the backend answers whether it is possible here, and the pane draws the
 * reason rather than a control that would do nothing.
 */
const props = defineProps({
  name: { type: String, required: true },
  runtime: { type: String, default: '' },
});

const emit = defineEmits(['apply']);

const { t } = useI18n();

// The variables, the agent and the mounts are compose overlays: the running
// container is still the old one until it is recreated.
const {
  settings,
  rows,
  busy,
  error,
  mounts,
  mountsBusy,
  mountsError,
  storedFor,
  pendingMounts,
  applies,
  load,
  saveMounts,
  save,
} = useSite(toRef(props, 'name'), toRef(props, 'runtime'), { onApply: () => emit('apply') });

watch(() => [props.name, props.runtime], load, { immediate: true });
</script>

<template>
  <v-card v-if="applies && settings" variant="flat" class="pane">
    <PaneHeader
      help="project-site"
      icon="mdi-tune-variant"
      :title="t('site.title')"
      :description="t('site.explain')"
    />

    <ErrorAlert v-if="error" :error="error" class="mb-3" />

    <div class="section-head mt-2 mb-2">
      <v-icon size="16" class="mr-2">mdi-code-braces</v-icon>{{ t('site.envTitle') }}
    </div>
    <p class="text-caption text-medium-emphasis mb-2">{{ t('site.envExplain') }}</p>

    <div v-for="(row, index) in rows" :key="index" class="d-flex ga-2 mb-2" data-test="env-row">
      <v-text-field
        v-model="row.key"
        :label="t('site.key')"
        density="compact"
        variant="outlined"
        hide-details
        class="flex-grow-0"
        style="max-width: 220px"
      />
      <v-text-field
        v-model="row.value"
        :label="t('site.value')"
        density="compact"
        variant="outlined"
        hide-details
      />
      <v-btn
        icon
        size="small"
        variant="text"
        :aria-label="t('site.removeRow')"
        @click="rows.splice(index, 1)"
      >
        <v-icon>mdi-close</v-icon>
      </v-btn>
    </div>

    <div class="d-flex ga-2 mb-4">
      <v-btn
        size="small"
        variant="text"
        prepend-icon="mdi-plus"
        @click="rows.push({ key: '', value: '' })"
      >
        {{ t('site.addRow') }}
      </v-btn>
      <v-spacer />
      <v-btn size="small" color="primary" variant="tonal" :loading="busy" @click="save()">
        {{ t('site.save') }}
      </v-btn>
    </div>

    <v-divider class="mb-3" />

    <div class="d-flex align-center ga-3">
      <v-switch
        :model-value="settings.directoryListing"
        color="primary"
        density="compact"
        hide-details
        :disabled="!settings.listingSupported || busy"
        :label="t('site.listing')"
        @update:model-value="save({ directoryListing: !settings.directoryListing })"
      />
    </div>
    <p class="text-caption text-medium-emphasis mb-3">
      {{
        settings.listingSupported
          ? t('site.listingHint')
          : t('site.listingUnsupported', { server: settings.server })
      }}
    </p>

    <div class="d-flex align-center ga-3">
      <v-switch
        :model-value="settings.sshAgent"
        color="primary"
        density="compact"
        hide-details
        :disabled="!settings.agentAvailable || busy"
        :label="t('site.sshAgent')"
        @update:model-value="save({ sshAgent: !settings.sshAgent })"
      />
    </div>
    <!-- The cost is on the switch that charges it: anything in that container
         can sign with every key in the agent for as long as it is up. -->
    <p
      class="text-caption mb-0"
      :class="settings.agentAvailable ? 'text-medium-emphasis' : 'text-warning'"
      data-test="ssh-hint"
    >
      {{ settings.agentAvailable ? t('site.sshAgentHint') : t('site.sshAgentNone') }}
    </p>

    <v-divider class="my-3" />

    <div class="section-head mb-2">
      <v-icon size="16" class="mr-2">mdi-folder-network-outline</v-icon>{{ t('site.mountsTitle') }}
    </div>
    <p class="text-caption text-medium-emphasis mb-2">{{ t('site.mountsExplain') }}</p>

    <ErrorAlert v-if="mountsError" :error="mountsError" class="mb-3" />

    <!-- A mount that arrived with a clone is shown, not applied, until it is
         saved here — the pane says so rather than leaving it to be guessed. -->
    <v-alert
      v-if="pendingMounts"
      type="warning"
      variant="tonal"
      density="compact"
      class="mb-3"
      data-test="mounts-pending"
    >
      {{ t('site.mountsPending') }}
    </v-alert>

    <div v-for="(row, index) in mounts" :key="index" class="mb-2" data-test="mount-row">
      <div class="d-flex ga-2 align-center">
        <v-text-field
          v-model="row.source"
          :label="t('site.mountSource')"
          placeholder="../cbglib"
          density="compact"
          variant="outlined"
          hide-details
        />
        <v-text-field
          v-model="row.target"
          :label="t('site.mountTarget')"
          placeholder="/var/www/cbglib"
          density="compact"
          variant="outlined"
          hide-details
        />
        <v-checkbox
          v-model="row.readOnly"
          :label="t('site.mountReadOnly')"
          density="compact"
          hide-details
          class="flex-grow-0"
        />
        <v-btn
          icon
          size="small"
          variant="text"
          :aria-label="t('site.removeMount')"
          @click="mounts.splice(index, 1)"
        >
          <v-icon>mdi-close</v-icon>
        </v-btn>
      </div>
      <template v-if="storedFor(row)">
        <p v-if="storedFor(row).error" class="text-caption text-error mb-0 mt-1">
          {{ storedFor(row).error }}
        </p>
        <p
          v-else
          class="text-caption mb-0 mt-1"
          :class="storedFor(row).approved ? 'text-medium-emphasis' : 'text-warning'"
        >
          {{
            storedFor(row).approved
              ? t('site.mountApproved', { path: storedFor(row).resolved })
              : t('site.mountNotApproved', { path: storedFor(row).resolved })
          }}
        </p>
      </template>
    </div>

    <div class="d-flex ga-2 mb-1">
      <v-btn
        size="small"
        variant="text"
        prepend-icon="mdi-plus"
        @click="mounts.push({ source: '', target: '', readOnly: true })"
      >
        {{ t('site.addMount') }}
      </v-btn>
      <v-spacer />
      <v-btn
        size="small"
        color="primary"
        variant="tonal"
        :loading="mountsBusy"
        data-test="mounts-save"
        @click="saveMounts()"
      >
        {{ t('site.saveMounts') }}
      </v-btn>
    </div>
    <p class="text-caption text-medium-emphasis mb-0">{{ t('site.mountsConsent') }}</p>
  </v-card>
</template>
