<script setup>
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { useAppStore } from '@/stores/app';
import { useOpener } from '@/composables/useOpener';
import { useSharedEnvEditor } from '@/composables/useEnvEditor';
import SettingsGroup from '@/components/SettingsGroup.vue';

/**
 * The About pane: what is running, whether there is a newer one, and the
 * paragraph somebody pastes into a bug report.
 *
 * The updater and the version are the page's, passed in: the page checks for
 * an update when it opens, whichever pane is showing, and a failed check is
 * reported on the page's error line rather than inside a pane that may not be
 * open. This pane draws the answer.
 */
const props = defineProps({
  /** `useUpdater()`, owned by the page. */
  updater: { type: Object, required: true },
  appVersion: { type: String, default: '' },
});

const { t } = useI18n();
const app = useAppStore();
const { openInBrowser } = useOpener();
const { error } = useSharedEnvEditor();

const { update, progress, checking, ready, betaChannel, check, install, setChannel } =
  props.updater;

/**
 * The one thing an About screen is actually asked for is the paragraph
 * somebody pastes into a bug report, so that is built here rather than left to
 * the reader to assemble from four separate cards. Everything in it is already
 * on screen; the button only saves the transcription.
 */
const RESOURCES = [
  { key: 'docs', icon: 'mdi-book-open-variant', url: 'https://stackvo.github.io/stackvo' },
  { key: 'source', icon: 'mdi-github', url: 'https://github.com/stackvo/stackvo' },
  { key: 'issues', icon: 'mdi-bug-outline', url: 'https://github.com/stackvo/stackvo/issues' },
  { key: 'sponsor', icon: 'mdi-coffee-outline', url: 'https://buymeacoffee.com/fahrettinaksoy' },
];

const OS_NAMES = { macos: 'macOS', windows: 'Windows', linux: 'Linux' };

const systemRows = computed(() => {
  const e = app.engine;
  return [
    { label: t('about.appVersion'), value: props.appVersion || '—' },
    { label: t('about.os'), value: OS_NAMES[app.preflight?.os] ?? app.preflight?.os ?? '—' },
    {
      label: t('about.docker'),
      value: e?.version ? `${e.version} (API ${e.apiVersion || '—'})` : t('engine.down'),
    },
    { label: t('about.context'), value: e?.context || '—' },
    { label: t('about.workspace'), value: app.workspace?.root || t('workspace.none') },
  ];
});

const copied = ref(false);
async function copySystemInfo() {
  const text = systemRows.value.map((r) => `${r.label}: ${r.value}`).join('\n');
  try {
    await navigator.clipboard.writeText(text);
    copied.value = true;
    setTimeout(() => (copied.value = false), 2000);
  } catch (e) {
    // Not fatal and not worth an error card: the same text is on screen and
    // can be selected. Reported so a silent no-op is not mistaken for success.
    error.value = e;
  }
}
</script>

<template>
  <!-- Identity first, and once. The version was a chip inside the
       update card, which is the one place it is least likely to be
       looked for — the question "what am I running" is asked far
       more often than "is there a newer one". -->
  <v-card variant="flat" class="about-hero">
    <div class="d-flex align-center ga-3 pa-4 flex-wrap">
      <v-avatar rounded="lg" size="36" color="primary">
        <v-icon size="18" icon="mdi-cube-outline" />
      </v-avatar>
      <div class="min-w-0">
        <div class="text-body-2 font-weight-medium">StackVo</div>
        <div class="text-caption text-medium-emphasis">{{ t('about.tagline') }}</div>
      </div>
      <v-spacer />
      <div class="d-flex align-center ga-2">
        <v-chip v-if="appVersion" size="small" variant="tonal" prepend-icon="mdi-tag">
          {{ appVersion }}
        </v-chip>
        <v-chip size="small" variant="tonal" prepend-icon="mdi-scale-balance">MIT</v-chip>
      </div>
    </div>
  </v-card>

  <SettingsGroup
    help="page-settings-updates"
    icon="mdi-update"
    :title="t('settings.updates')"
    :description="t('settings.updatesDesc')"
  >
    <template #append>
      <v-chip v-if="appVersion" size="small" variant="tonal">
        {{ t('settings.version') }} {{ appVersion }}
      </v-chip>
      <v-btn
        size="x-small"
        variant="text"
        icon="mdi-refresh"
        :aria-label="t('settings.checkForUpdates')"
        :loading="checking"
        @click="check"
      />
    </template>

    <!-- Stated plainly rather than left to fail as a signature error
         at check time: without a compiled-in public key there is
         nothing to verify a bundle against, so updates cannot work at
         all and that is a property of the build, not of the server. -->
    <v-alert v-if="ready === false" type="warning" variant="tonal" class="mb-2">
      <div class="text-caption">{{ t('settings.updaterUnconfigured') }}</div>
    </v-alert>

    <!-- Beta is "stable, plus pre-releases", never a sibling stream:
         a beta install keeps receiving every stable release, and a
         stable install never sees a pre-release. The hint says the
         endpoint changes at the next launch, because that is when
         the updater plugin reads its endpoint list. -->
    <v-switch
      :model-value="betaChannel"
      :label="t('settings.betaChannel')"
      :hint="t('settings.betaChannelHint')"
      persistent-hint
      density="compact"
      color="primary"
      class="mb-2"
      @update:model-value="(v) => setChannel(!!v)"
    />

    <div v-if="!update" class="text-caption text-medium-emphasis">
      {{ checking ? t('app.loading') : t('settings.upToDate') }}
    </div>

    <div v-else>
      <div class="text-body-2 mb-1">
        {{ t('settings.updateAvailable', { version: update.version }) }}
      </div>
      <!-- `lang=""` — undetermined. This is the publisher's release
           note travelling in the updater manifest, not a string this
           application wrote, and nothing here knows what language it
           is in. Same rule as a container's output and a sidecar's
           description; see `language-of-parts.spec.js`. -->
      <pre v-if="update.notes" class="text-caption notes" lang="">{{ update.notes }}</pre>

      <v-progress-linear
        v-if="progress"
        :model-value="progress.total ? (progress.downloaded / progress.total) * 100 : 0"
        color="primary"
        height="4"
        rounded
        class="my-2"
      />

      <v-btn size="small" color="primary" variant="flat" :disabled="!!progress" @click="install">
        {{ t('settings.installUpdate') }}
      </v-btn>
      <!-- Tauri verifies the bundle signature against the key compiled
           into this build before anything is written. -->
      <div class="text-caption text-medium-emphasis mt-2">
        {{ t('settings.updateSigned') }}
      </div>
    </div>
  </SettingsGroup>
  <!-- What a bug report needs, in the order somebody reading one
       wants it, and copyable in a single action. Assembling this by
       hand from four cards is the step that gets skipped, and a
       report without it costs a round trip. -->
  <SettingsGroup
    help="page-settings-system"
    icon="mdi-information-outline"
    :title="t('about.system')"
    :description="t('about.systemDesc')"
  >
    <template #append>
      <v-btn
        size="small"
        variant="tonal"
        :prepend-icon="copied ? 'mdi-check' : 'mdi-content-copy'"
        @click="copySystemInfo"
      >
        {{ copied ? t('about.copied') : t('about.copy') }}
      </v-btn>
    </template>

    <div v-for="row in systemRows" :key="row.label" class="d-flex justify-space-between py-1 ga-4">
      <span class="text-caption text-medium-emphasis">{{ row.label }}</span>
      <span class="text-caption text-right break">{{ row.value }}</span>
    </div>
  </SettingsGroup>

  <SettingsGroup
    help="page-settings-resources"
    icon="mdi-link-variant"
    :title="t('about.resources')"
    :description="t('about.resourcesDesc')"
  >
    <v-list density="comfortable" bg-color="transparent" class="pa-0 about-links">
      <v-list-item
        v-for="r in RESOURCES"
        :key="r.key"
        :prepend-icon="r.icon"
        :title="t(`about.links.${r.key}`)"
        rounded="lg"
        @click="openInBrowser(r.url)"
      >
        <template #append>
          <v-icon size="x-small" icon="mdi-open-in-new" />
        </template>
      </v-list-item>
    </v-list>
  </SettingsGroup>

  <div class="text-caption text-medium-emphasis text-center py-2">
    {{ t('about.copyright') }}
  </div>
</template>

<style scoped>
/* The identity card is a group card like the three under it.
 *
 * It used to be its own thing — an accent tint, a `pa-5` body, a `text-h6`
 * name and a hard-coded `border-radius: 12px` — on the argument that a
 * masthead should not read as one more setting. On screen it read as a
 * different application: a wider card with a rounder corner (the 12px stayed
 * put while every other box on the page followed the appearance setting), a
 * taller header, and a gap under it that was `mb-4` on top of the section's
 * own `ga-4` — thirty-two pixels where every other pair had sixteen.
 *
 * So it borrows `SettingsGroup`'s surface rather than restating one, and its
 * header is the 36px avatar plus body/caption pair every group on this page
 * has. What still distinguishes it is what should: it is first, and it is the
 * only card with no help button. */
.about-hero {
  background: rgba(var(--v-theme-surface-bright), 0.55);
  border: thin solid rgba(var(--v-border-color), calc(var(--v-border-opacity) / 2));
}

.about-links :deep(.v-list-item) {
  background: transparent;
}
.about-links :deep(.v-list-item:hover) {
  background: rgba(var(--v-theme-on-surface), 0.06);
}

.notes {
  white-space: pre-wrap;
  margin: 4px 0;
  opacity: 0.75;
}
</style>
