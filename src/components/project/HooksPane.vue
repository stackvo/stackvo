<script setup>
import { onMounted, toRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { useHooks } from '@/composables/useHooks';
import ErrorAlert from '@/components/ErrorAlert.vue';
import PaneHeader from '@/components/PaneHeader.vue';

/**
 * What this project runs when it starts, stops or is rebuilt.
 *
 * ## The screen exists because the commands come from a repository
 *
 * A hook is written by whoever wrote the repository, and pressing Start runs
 * it. The steps that run inside the project's own container are not the
 * problem — that container already runs the repository's code. The ones that
 * run on *this machine* are, and they run only after somebody has read them
 * here and approved them.
 *
 * So the commands are printed in full, one per row, with where each one runs
 * beside it. A summary — "3 hooks" — would be a screen that makes approving
 * easier than reading, which is the opposite of what it is for.
 *
 * ## Approval carries the digest back
 *
 * The button sends the digest the plan arrived with, not just the project name.
 * If the manifest changed between this being drawn and the button being
 * pressed, the backend refuses — so the approval is a receipt for the list on
 * screen rather than a vote of confidence in the project.
 */
const props = defineProps({
  name: { type: String, required: true },
});

const { t } = useI18n();

const {
  error,
  loading,
  saving,
  declared,
  anyHost,
  digest,
  awaitingConsent,
  policyBlock,
  load,
  approve,
  revoke,
} = useHooks(toRef(props, 'name'));

onMounted(load);
watch(() => props.name, load);
</script>

<template>
  <v-card v-if="declared.length || loading" variant="flat" class="pane">
    <PaneHeader
      help="project-hooks"
      icon="mdi-hook"
      :title="t('hooks.title')"
      :description="t('hooks.explain')"
    />

    <ErrorAlert v-if="error" :error="error" class="mb-3" />

    <!-- An administrator's decision, which the person here cannot answer. Said
         once rather than on every row it applies to. -->
    <v-alert v-if="policyBlock" type="info" variant="tonal" density="compact" class="mb-3">
      <div class="text-caption">
        {{ policyBlock === 'policy-off' ? t('hooks.policyOff') : t('hooks.policyHost') }}
      </div>
    </v-alert>

    <div v-for="plan in declared" :key="plan.event" class="mb-4">
      <div class="text-caption text-medium-emphasis mb-1">{{ plan.event }}</div>
      <div v-for="(step, i) in plan.steps" :key="i" class="step">
        <v-chip size="x-small" :color="step.kind === 'host' ? 'warning' : ''" label class="mr-2">
          {{ step.kind === 'host' ? t('hooks.onThisMachine') : t('hooks.inContainer') }}
        </v-chip>
        <!-- Printed whole. A truncated command is one nobody can approve. -->
        <code class="step-command">{{ step.command }}</code>
        <v-icon v-if="step.blocked" size="14" class="ml-2 text-medium-emphasis">
          mdi-cancel
        </v-icon>
      </div>
    </div>

    <template v-if="anyHost && !policyBlock">
      <v-alert v-if="awaitingConsent" type="warning" variant="tonal" density="compact" class="mb-2">
        <div class="text-caption">{{ t('hooks.needsConsent') }}</div>
      </v-alert>
      <div v-else class="text-caption text-medium-emphasis mb-2">
        <v-icon size="14" class="mr-1">mdi-check</v-icon>{{ t('hooks.approved') }}
      </div>

      <v-btn
        v-if="awaitingConsent"
        size="small"
        color="warning"
        variant="flat"
        :loading="saving"
        :disabled="!digest"
        @click="approve"
      >
        {{ t('hooks.approve') }}
      </v-btn>
      <v-btn v-else size="small" variant="text" :loading="saving" @click="revoke">
        {{ t('hooks.revoke') }}
      </v-btn>
    </template>
  </v-card>
</template>

<style scoped>
.step {
  display: flex;
  align-items: center;
  padding: 3px 0;
  font-size: 0.75rem;
}

.step-command {
  min-width: 0;
  word-break: break-all;
}
</style>
