<script setup>
import { onMounted } from 'vue';
import { useI18n } from 'vue-i18n';
import { useBootstrap } from '@/composables/useBootstrap';
import ErrorAlert from '@/components/ErrorAlert.vue';

/**
 * The step between "everything it needs is here" and the app itself.
 *
 * The requirements gate answers *can* this run. It does not make it run, and
 * for one launch — the first — the difference is the whole experience: every
 * check went green and the app opened on a dashboard behind a proxy that was
 * not started, on a stack that had never been assembled. `stackvo.loc` did not
 * answer, and nothing on screen said it was supposed to be doing anything about
 * that.
 *
 * So the two things that have to happen once, happen here, in front of the
 * person waiting for them: the compose files get written, and the core stack
 * comes up.
 *
 * ## Once, and only on the way in
 *
 * Keyed on whether the app directory has ever been generated into, not on
 * whether the stack is up right now. Somebody who deliberately stopped
 * everything and reopened the app wants their dashboard, not to be walked
 * through a setup they have already done — and a screen that reappears every
 * time you stop the stack is a screen people learn to click past.
 */
const { t } = useI18n();

const emit = defineEmits(['done']);

const { STEPS, failed, error, untrusted, waitingForPassword, running, progress, state, run } =
  useBootstrap({ onDone: () => emit('done') });

const ICONS = {
  done: 'mdi-check-circle',
  running: 'mdi-progress-clock',
  failed: 'mdi-close-circle',
  pending: 'mdi-circle-outline',
};
const COLORS = { done: 'success', running: 'primary', failed: 'error', pending: 'grey' };

onMounted(run);
</script>

<template>
  <div class="gate">
    <div class="gate-inner">
      <div class="brand">
        <span class="font-weight-bold">Stack</span><span class="font-weight-light">Vo</span>
      </div>

      <h1 class="text-h5 font-weight-bold text-center">{{ t('bootstrap.title') }}</h1>
      <p class="text-body-2 text-medium-emphasis text-center mt-2 mb-6">
        {{ t('bootstrap.subtitle') }}
      </p>

      <ErrorAlert :error="error" type="error" class="mb-4" />

      <v-alert
        v-if="untrusted"
        type="warning"
        variant="tonal"
        density="comfortable"
        class="mb-4"
        :text="t('bootstrap.untrusted')"
      />

      <v-card>
        <div class="px-4 pt-4 pb-3">
          <!-- Named for the same reason `RequirementsGate` names its bar, and
               `StatCard` now does: Vuetify emits `role="progressbar"` with a
               value and no name, so a screen reader announces a number with
               nothing attached to it. This one matters most of the three — it
               is the first-run screen, and the user is waiting on it. -->
          <v-progress-linear
            :model-value="progress"
            :indeterminate="running"
            :aria-label="t('bootstrap.title')"
            height="6"
            rounded
            color="primary"
          />
        </div>

        <v-divider />

        <div v-for="(step, index) in STEPS" :key="step" class="step">
          <v-icon :color="COLORS[state(index)]" size="20" class="mt-1">
            {{ ICONS[state(index)] }}
          </v-icon>
          <div class="min-w-0">
            <div class="text-body-2 font-weight-medium">{{ t(`bootstrap.${step}`) }}</div>
            <div class="text-caption text-medium-emphasis">
              {{ t(`bootstrap.${step}Detail`) }}
            </div>
            <div
              v-if="step === 'trust' && waitingForPassword"
              class="text-caption text-warning mt-1"
            >
              {{ t('bootstrap.waitingForPassword') }}
            </div>
          </div>
        </div>
      </v-card>

      <template v-if="failed !== null">
        <v-btn
          block
          size="large"
          color="primary"
          variant="flat"
          class="mt-5"
          prepend-icon="mdi-refresh"
          :loading="running"
          @click="run"
        >
          {{ t('bootstrap.retry') }}
        </v-btn>
      </template>
    </div>
  </div>
</template>

<style scoped src="@/styles/gate.css"></style>
