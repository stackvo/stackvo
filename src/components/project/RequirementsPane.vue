<script setup>
import { toRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { useRequirements } from '@/composables/useRequirements';
import SettingsGroup from '@/components/SettingsGroup.vue';
import ErrorAlert from '@/components/ErrorAlert.vue';

/**
 * What this project says it needs, and whether this machine gives it.
 *
 * The pane keeps two lists apart that it would be easy to merge, and the
 * separation is the feature. **Declared** comes from `stackvo.json`, which is
 * committed — somebody wrote it down and a colleague cloned it. **Suggested**
 * comes from the project's own `.env`, which is a guess this app made from
 * `DB_CONNECTION=pgsql` and the like. Presenting a guess as a commitment is how
 * a repository ends up declaring a service nobody chose, and the declaration is
 * exactly the thing the next person will trust without checking.
 *
 * So a suggestion is never enabled and never written on its own: it is offered,
 * and writing it is a separate click that changes a file in their repository.
 */
const props = defineProps({
  name: { type: String, required: true },
});
const emit = defineEmits(['apply']);

const { t } = useI18n();

// The .env is written once `apply` fires; regenerating and starting is the
// page's, because it is a long operation with its own progress console.
const {
  state,
  picked,
  error,
  loading,
  busy,
  written,
  missing,
  unknown,
  empty,
  presetPending,
  load,
  applyPreset,
  declare,
  apply,
} = useRequirements(toRef(props, 'name'), { onApply: (services) => emit('apply', services) });

watch(() => props.name, load, { immediate: true });

defineExpose({ load });
</script>

<template>
  <SettingsGroup
    help="project-requirements"
    icon="mdi-cube-scan"
    :title="t('requirements.title')"
    :description="t('requirements.description')"
  >
    <ErrorAlert v-if="error" :error="error" class="mb-4" />
    <v-progress-linear v-if="loading" indeterminate class="mb-2" />

    <div v-if="empty && !loading" class="text-body-2 text-medium-emphasis">
      {{ t('requirements.none') }}
    </div>

    <!-- The half a manifest cannot carry: `services` says which, a preset says
         which VERSIONS and the shareable settings beside them. It sits at
         `stackvo.preset.json` beside the manifest, so a clone brings it — which
         is the whole of what was missing, because before this the flow began
         with a colleague saying where they had put the file. -->
    <v-alert
      v-if="presetPending"
      type="info"
      variant="tonal"
      density="compact"
      class="mb-4"
      :icon="'mdi-package-variant-closed'"
    >
      <div class="text-body-2">
        {{ t('requirements.preset.pending', { count: presetPending.plan.changes.length }) }}
        <span v-if="presetPending.name" lang="" class="font-weight-medium">
          — {{ presetPending.name }}
        </span>
      </div>
      <div v-if="presetPending.description" lang="" class="text-caption mt-1">
        {{ presetPending.description }}
      </div>
      <template #append>
        <v-btn size="small" variant="tonal" :loading="busy" @click="applyPreset">
          {{ t('requirements.preset.apply') }}
        </v-btn>
      </template>
    </v-alert>

    <!-- ---- declared ---------------------------------------------------- -->
    <template v-if="state.declared.length">
      <div class="text-caption text-medium-emphasis mb-2">
        {{ t('requirements.declaredBy') }}
      </div>
      <v-list density="compact" class="bg-transparent">
        <v-list-item v-for="s in state.declared" :key="s.id" class="px-0">
          <template #prepend>
            <v-icon
              :icon="
                !s.known
                  ? 'mdi-help-circle-outline'
                  : s.enabled
                    ? 'mdi-check-circle-outline'
                    : 'mdi-circle-outline'
              "
              :color="!s.known ? 'warning' : s.enabled ? 'success' : undefined"
              class="mr-3"
            />
          </template>
          <v-list-item-title class="text-body-2">{{ s.id }}</v-list-item-title>
          <v-list-item-subtitle class="text-caption">
            {{
              !s.known
                ? t('requirements.state.unknown')
                : s.enabled
                  ? t('requirements.state.enabled')
                  : t('requirements.state.missing')
            }}
          </v-list-item-subtitle>
        </v-list-item>
      </v-list>

      <v-alert
        v-if="unknown.length"
        type="warning"
        variant="tonal"
        density="comfortable"
        class="mb-4"
        :text="t('requirements.unknownExplained')"
      />

      <div v-if="missing.length" class="d-flex align-center ga-3 flex-wrap mb-2">
        <v-btn
          color="primary"
          variant="tonal"
          :loading="busy"
          prepend-icon="mdi-play-circle-outline"
          @click="apply"
        >
          {{ t('requirements.enable', { count: missing.length }) }}
        </v-btn>
        <span class="text-caption text-medium-emphasis">
          {{ t('requirements.enableDetail') }}
        </span>
      </div>
    </template>

    <!-- ---- suggested --------------------------------------------------- -->
    <template v-if="state.suggested.length">
      <v-divider v-if="state.declared.length" class="my-4" />

      <div class="text-caption text-medium-emphasis mb-1">
        {{ t('requirements.suggestedBy') }}
      </div>
      <!-- Said before the checkboxes: this is a guess, and the file it would be
           written into is the one their colleague will trust. -->
      <div class="text-caption text-medium-emphasis mb-2">
        {{ t('requirements.suggestedCaveat') }}
      </div>

      <v-checkbox
        v-for="s in state.suggested"
        :key="s.service"
        v-model="picked"
        :value="s.service"
        density="compact"
        hide-details
        class="mt-0"
      >
        <template #label>
          <span class="text-body-2">{{ s.service }}</span>
          <span class="text-caption text-medium-emphasis ml-2">
            {{ t('requirements.becauseOf', { key: s.key }) }}
          </span>
        </template>
      </v-checkbox>

      <v-btn
        class="mt-3"
        variant="tonal"
        :loading="busy"
        :disabled="!picked.length"
        prepend-icon="mdi-content-save-outline"
        @click="declare"
      >
        {{ t('requirements.declare', { count: picked.length }) }}
      </v-btn>
    </template>

    <v-alert
      v-if="written"
      type="success"
      variant="tonal"
      density="comfortable"
      class="mt-4"
      :text="t('requirements.written')"
    />
  </SettingsGroup>
</template>
