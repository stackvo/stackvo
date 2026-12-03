<script setup>
import { useI18n } from 'vue-i18n';

/**
 * Focus's plan, before anything stops: what will be stopped, what is kept and
 * why. The state is `useProjectFocus`'s; this draws it.
 */
defineProps({
  plan: { type: Object, default: null },
  busy: { type: Boolean, default: false },
});
const open = defineModel({ type: Boolean, default: false });
const emit = defineEmits(['apply']);

const { t } = useI18n();
</script>

<template>
  <v-dialog v-model="open" max-width="560">
    <v-card>
      <v-card-title class="text-h6">{{ t('focus.title') }}</v-card-title>
      <v-card-text>
        <v-progress-circular v-if="!plan" indeterminate size="24" />

        <template v-else>
          <!-- The refusal, said with the field named. Acting on an empty
             `services` list would stop the whole workspace on the strength
             of something nobody filled in. -->
          <v-alert v-if="plan.declaresNothing" type="warning" variant="tonal" density="compact">
            {{ t('focus.declaresNothing') }}
          </v-alert>

          <!-- Already focused is a real state and reads as one. -->
          <v-alert v-else-if="!plan.stop.length" type="info" variant="tonal" density="compact">
            {{ t('focus.nothingToStop') }}
          </v-alert>

          <template v-else>
            <p class="text-body-2 mb-2">
              {{ t('focus.willStop', { count: plan.stop.length }) }}
            </p>
            <v-chip
              v-for="verdict in plan.stop"
              :key="verdict.id"
              size="small"
              class="mr-1 mb-1"
              color="warning"
              variant="tonal"
            >
              {{ verdict.id }}
            </v-chip>

            <p class="text-body-2 mt-4 mb-2">{{ t('focus.willKeep') }}</p>
            <!-- The reason is on the chip, because "your project asks for
               this" and "something your project asks for needs this" are
               different sentences and the second is the surprising one. -->
            <v-chip
              v-for="verdict in plan.keep"
              :key="verdict.id"
              size="small"
              class="mr-1 mb-1"
              variant="tonal"
              :color="verdict.reason === 'declared' ? 'success' : undefined"
            >
              {{ verdict.id }}
              <span v-if="verdict.reason === 'dependency'" class="ml-1 text-caption">
                · {{ t('focus.becauseDependency') }}
              </span>
            </v-chip>
          </template>
        </template>
      </v-card-text>
      <v-card-actions>
        <v-spacer />
        <v-btn variant="text" @click="open = false">{{ t('app.cancel') }}</v-btn>
        <v-btn
          v-if="plan && !plan.declaresNothing && plan.stop.length"
          color="primary"
          variant="flat"
          :loading="busy"
          @click="emit('apply')"
        >
          {{ t('focus.apply') }}
        </v-btn>
      </v-card-actions>
    </v-card>
  </v-dialog>
</template>
