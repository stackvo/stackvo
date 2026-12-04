<script setup>
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';

/**
 * The `.env` → `instances.json` handover, as the Market page offers it.
 *
 * What it would do is spelled out first: the version a moving tag resolves to
 * and the volume that gets adopted are the two facts a person needs *before*
 * agreeing, not in a log afterwards. The state and the acts are `useMarket`'s.
 */
const props = defineProps({
  /** `useMarket()`, owned by the page. */
  market: { type: Object, required: true },
});

const { t } = useI18n();

/**
 * Is a missing package the *only* thing stopping the handover?
 *
 * Then the button is the whole sentence and the prose above it was the same
 * fact in another register. Anything else — a service the catalogue has never
 * heard of, a port that cannot be found — has no button, so it keeps its
 * explanation.
 */
const onlyMissingPackages = computed(() => {
  const blockers = props.market.handover.value?.blockers ?? [];
  const missing = props.market.handoverMissing.value;
  return (
    blockers.length > 0 &&
    missing.length > 0 &&
    blockers.every((b) => b.kind === 'versionNotInstalled') &&
    missing.every((m) => m.installable)
  );
});
</script>

<template>
  <!-- The `.env` → instances.json handover.
   Shown before the catalogue rather than under it, because on a
   workspace that has not migrated the instance list below is empty
   for a reason that has nothing to do with what is installed. What it
   would do is spelled out first: the version a moving tag resolves to
   and the volume that gets adopted are the two facts a person needs
   *before* agreeing, not in a log afterwards. -->
  <v-alert
    v-if="market.handoverPending.value || market.handoverBlocked.value"
    :type="market.handoverBlocked.value ? 'warning' : 'info'"
    variant="tonal"
    class="mb-4"
  >
    <div class="text-subtitle-2 mb-1">{{ t('marketView.handoverTitle') }}</div>

    <!-- One statement of the problem, not two.
       When the only thing standing in the way is a package that is not
       here — which is the ordinary case, and the whole of it on a
       workspace that has never opened the Market — the long refusal and
       the list of what to install said the same fact twice, in two
       registers, one above the other. The refusal is worth reading when
       it is about something a button cannot fix; when it is about a
       missing package the button *is* the sentence. -->
    <template v-if="onlyMissingPackages">
      <div class="text-body-2 mb-2">
        {{ t('marketView.handoverMissing', { n: market.handoverMissing.value.length }) }}
      </div>
      <div class="text-caption font-mono mb-2">
        {{ market.handoverMissing.value.map((m) => `${m.service}@${m.version}`).join(', ') }}
      </div>
      <v-btn
        color="primary"
        variant="flat"
        size="small"
        prepend-icon="mdi-download-outline"
        :loading="market.working.value === 'handover'"
        @click="market.installMissing"
      >
        {{ t('marketView.handoverInstallAll') }}
      </v-btn>
    </template>

    <template v-else>
      <div class="text-body-2 mb-2">
        {{
          market.handoverBlocked.value
            ? t('marketView.handoverBlocked')
            : t('marketView.handoverBody', {
                n: market.handover.value?.instances.length ?? 0,
              })
        }}
      </div>

      <ul class="text-caption mb-2">
        <li v-for="row in market.handover.value?.blockers ?? []" :key="row.kind + row.subject">
          {{
            t(`marketView.handoverNote.${row.kind}`, {
              subject: row.subject,
              detail: row.detail,
            })
          }}
        </li>
        <li v-for="row in market.handover.value?.notes ?? []" :key="row.kind + row.subject">
          {{
            t(`marketView.handoverNote.${row.kind}`, {
              subject: row.subject,
              detail: row.detail,
            })
          }}
        </li>
      </ul>

      <!-- A package that is not in the catalogue either. No button can
         answer it — the source is wrong, or `.env` names a version that
         was never published — so it keeps its own sentence rather than
         being folded into the generic refusal above. -->
      <ul class="text-caption mb-2">
        <li
          v-for="m in market.handoverMissing.value.filter((m) => !m.installable)"
          :key="`${m.service}@${m.version}`"
        >
          {{
            t('marketView.handoverNotInCatalogue', {
              subject: `${m.service}@${m.version}`,
            })
          }}
        </li>
      </ul>

      <v-btn
        v-if="market.handoverMissing.value.some((m) => m.installable)"
        color="primary"
        variant="tonal"
        size="small"
        class="mb-2"
        prepend-icon="mdi-download-outline"
        :loading="market.working.value === 'handover'"
        @click="market.installMissing"
      >
        {{ t('marketView.handoverInstallAll') }}
      </v-btn>

      <!-- Only beside the button that does it.
         It used to show while the migration was blocked, where it is an
         answer to a question nobody has yet — and it named two files,
         which is how the app protects itself rather than anything the
         person at the keyboard does. The mechanics stay, in the title,
         for whoever is actually undoing one. -->
      <div
        v-if="market.handoverPending.value"
        class="text-caption text-medium-emphasis mb-2"
        :title="t('marketView.handoverRevertHow')"
      >
        {{ t('marketView.handoverRevert') }}
      </div>

      <v-btn
        v-if="market.handoverPending.value"
        color="primary"
        variant="flat"
        size="small"
        prepend-icon="mdi-database-arrow-right-outline"
        :loading="market.working.value === 'handover'"
        @click="market.migrate"
      >
        {{ t('marketView.handoverApply') }}
      </v-btn>
    </template>
  </v-alert>
</template>

<style scoped>
.font-mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  overflow-wrap: anywhere;
}
</style>
