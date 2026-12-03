<script setup>
import { computed, nextTick, onMounted, ref, watch } from 'vue';
import { useRoute } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { getVersion } from '@tauri-apps/api/app';
import { useIconRail } from '@/composables/useIconRail';
import { useAppStore } from '@/stores/app';
import { usePrefsStore } from '@/stores/prefs';
import { useCertificates } from '@/composables/useCertificates';
import { useCatalog } from '@/composables/useCatalog';
import { useEnvEditor, provideEnvEditor } from '@/composables/useEnvEditor';
import { useStackActions } from '@/composables/useStackActions';
import { useUpdater } from '@/composables/useUpdater';
import { lazyExport } from '@/lib/lazy';
import { SECTION_GROUPS, SECTIONS } from '@/views/settings-sections';
import ErrorAlert from '@/components/ErrorAlert.vue';
import PolicyNotice from '@/components/settings/PolicyNotice.vue';
import PageLayout from '@/components/PageLayout.vue';
import SettingsSection from '@/components/SettingsSection.vue';

/**
 * The panes, one chunk per rail group, fetched the first time a pane of that
 * group opens.
 *
 * Only one section is ever on screen, and the page used to pay for all of them
 * before it could draw the first — the tonal-palette maths, the catalogue's
 * source tester, the diagnostics bundle. A chunk per group rather than per
 * pane: each chunk carries its own import and preload lists, and nineteen of
 * them cost more bytes than the grouping saves on first open. A chunk that
 * fails to load reloads the window once, as a route's does; see `lib/lazy.js`.
 */
const appPanes = () => import('@/components/settings/groups/app.js');
const workspacePanes = () => import('@/components/settings/groups/workspace.js');
const stackPanes = () => import('@/components/settings/groups/stack.js');
const helpPanes = () => import('@/components/settings/groups/help.js');
const AppearancePane = lazyExport(appPanes, 'AppearancePane');
const LocalisationPane = lazyExport(appPanes, 'LocalisationPane');
const PreferencesPane = lazyExport(appPanes, 'PreferencesPane');
const AgentsPane = lazyExport(appPanes, 'AgentsPane');
const LocalApiPane = lazyExport(appPanes, 'LocalApiPane');
const ToolingPane = lazyExport(appPanes, 'ToolingPane');
const MachineCommandsPane = lazyExport(appPanes, 'MachineCommandsPane');
const WorkspacePane = lazyExport(workspacePanes, 'WorkspacePane');
const DomainPane = lazyExport(workspacePanes, 'DomainPane');
const DnsPane = lazyExport(workspacePanes, 'DnsPane');
const RoutesPane = lazyExport(workspacePanes, 'RoutesPane');
const IdlePane = lazyExport(workspacePanes, 'IdlePane');
const CertificatesPane = lazyExport(workspacePanes, 'CertificatesPane');
const SecretsPane = lazyExport(workspacePanes, 'SecretsPane');
const ServerLimitsPane = lazyExport(stackPanes, 'ServerLimitsPane');
const CataloguePane = lazyExport(stackPanes, 'CataloguePane');
const PhpPane = lazyExport(stackPanes, 'PhpPane');
const DiagnosticsPane = lazyExport(helpPanes, 'DiagnosticsPane');
const AuditPane = lazyExport(helpPanes, 'AuditPane');
const AboutPane = lazyExport(helpPanes, 'AboutPane');

const { t, locale } = useI18n();
const app = useAppStore();
const prefsStore = usePrefsStore();

/**
 * The `.env` editor, shared by six panes on this screen.
 *
 * Lifted into `useEnvEditor` in the pane split: it is the machinery that kept those
 * panes from being extracted one at a time, because they all edit one file
 * through one set of refs. Destructured here so the existing template bindings
 * keep their names.
 */
const envEditor = provideEnvEditor(useEnvEditor());
const {
  error: envError,
  lastSaved,
  loadDefaults: loadEnvDefaults,
  load: loadEnv,
  save: saveEnv,
  clearPending,
} = envEditor;

/**
 * Compose-level control lives here rather than in the app bar: the bar's
 * quick actions start, stop and restart the containers that exist, while these
 * regenerate and recreate them. `down` in particular could not exist in the
 * web UI at all — stopping the stack would have stopped the container serving
 * the dashboard. Failures land on this page's one error line.
 */
const stack = useStackActions(envError);
const { busy: stackBusy } = stack;

/**
 * Updates. Checked when the page opens, whichever pane is showing, so a
 * signature failure is on the error line at once; the About pane draws the
 * rest. See `useUpdater` for why every failure there is `PERMISSION_DENIED`.
 */
const updater = useUpdater({ error: envError });
const appVersion = ref('');

/**
 * Which pane is open.
 *
 * `?tab=` is honoured so another screen can send somebody to the right one —
 * the crash notice on the shell does, and landing on Appearance with a
 * "diagnostics" errand is a link that technically worked. An unknown value
 * falls back rather than showing an empty page: a stale link is a wrong tab,
 * not a broken settings screen.
 */
const route = useRoute();
const tab = ref('appearance');

/**
 * Every pane opens at its own top.
 *
 * One scrolling element serves all of them, so the offset carried over: the
 * catalogue pane is several screens tall, and picking anything shorter from
 * the rail after scrolling through it rendered that pane's content above the
 * viewport. The rail said one thing had been selected and the page showed the
 * end of it, or nothing at all — the same fault `ProjectDetail` fixed for its
 * own rail, and the same fix, because the two pages are the same shape.
 *
 * After the DOM has the new pane in it. Resetting before that sets the offset
 * on the old, taller content and the browser clamps it straight back when the
 * shorter pane replaces it.
 *
 * `scrollTop`, not `scrollTo` — jsdom implements the property and not the
 * method, so the method throws inside the watcher on every mount test while
 * the suite stays green and only stderr says so.
 */
const scrollEl = ref(null);
watch(tab, () =>
  nextTick(() => {
    if (scrollEl.value) scrollEl.value.scrollTop = 0;
  })
);

/** Only groups that have panes, so an empty heading can never render. */
const groupedSections = computed(() =>
  SECTION_GROUPS.map((g) => ({ ...g, items: SECTIONS.filter((s) => s.group === g.key) })).filter(
    (g) => g.items.length
  )
);

const section = computed(() => SECTIONS.find((s) => s.key === tab.value) ?? SECTIONS[0]);

/**
 * Icons only while the window is narrow — the reasoning is in the composable,
 * which the project detail rail shares.
 *
 * The 900 is this page's own: under it the rail is not a rail at all, it
 * becomes a strip above the pane, and there the labels are what make a wrapped
 * row of icons readable.
 */
const railOnly = useIconRail(900);

async function pickWorkspace() {
  const result = await stack.pickWorkspace();
  if (result) {
    app.workspace = result;
    loadEnv();
  }
}

/**
 * The shipped defaults and the service catalog, read together because the two
 * panes that need them open together. The `.env` half is the composable's.
 */
async function loadDefaults() {
  await loadEnvDefaults();
  await useCatalog().load();
}

/**
 * Changing the suffix rewrites every routing label and moves what the
 * certificate has to cover, but none of that reaches the running stack until
 * the files are regenerated. Clears the notice only if the regenerate actually
 * succeeded.
 */
async function regenerateAfterChange() {
  await stack.run(stack.regenerate);
  if (!envError.value) clearPending();
}

/**
 * The store's cached TLD has to follow the file, or every domain the app shows
 * is the previous suffix until a reload. Passed to the composable rather than
 * done after it, so it lands before the "saved" confirmation appears.
 */
const save = () => saveEnv(() => app.refreshTld());

/**
 * The window needs one preference before any pane opens: the language.
 *
 * Applied directly rather than through `setLocale` — that persists and relabels
 * the tray, and writing back the value just read on every mount is noise. The
 * pane that *edits* preferences owns the rest, autostart included.
 */
async function loadPrefs() {
  const loaded = await prefsStore.load();
  if (loaded?.locale) locale.value = loaded.locale;
}

/**
 * The certificate state, shared with `CertificatesPane`.
 *
 * Only `stale` is read here — it badges the rail entry, and a badge that only
 * appears once you have navigated to the pane it points at is decoration. The
 * pane owns the loading and the two actions; see `useCertificates`.
 */
const { stale: certStale } = useCertificates();

onMounted(async () => {
  // Before anything is fetched, so the requested pane is the first one drawn
  // rather than one that appears after a boot.
  const wanted = String(route.query.tab ?? '');
  if (wanted && SECTIONS.some((s) => s.key === wanted)) tab.value = wanted;

  loadEnv();
  loadDefaults();
  loadPrefs();
  appVersion.value = await getVersion().catch(() => '');
  // No key means no check can succeed; asking anyway only produces a
  // signature error that looks like the server's fault.
  if (await updater.configure()) updater.check();
});
</script>

<template>
  <PageLayout
    help="page-settings"
    top-icon="mdi-cog"
    :top-title="t('app.settings')"
    :top-subtitle="t('settings.subtitle')"
    hide-bar
  >
    <div class="settings-layout">
      <div ref="scrollEl" class="settings-scroll">
        <!-- One error surface for the whole page. Every action here writes to
             the same ref, and a banner that lives inside one group would be
             invisible for the four that are not open. -->
        <ErrorAlert :error="envError" type="error" class="mb-4" />

        <!-- Above the sections rather than inside one: a managed machine is a
             fact about every pane on this page, and a policy that failed to
             parse is a fact somebody has to see wherever they happen to be. -->
        <PolicyNotice />

        <SettingsSection
          :icon="section.icon"
          :title="t(section.label)"
          :description="t(section.desc)"
        >
          <!-- ---- appearance ------------------------------------------------ -->
          <template v-if="tab === 'appearance'">
            <AppearancePane />
          </template>

          <template v-if="tab === 'localisation'">
            <LocalisationPane />
          </template>

          <template v-if="tab === 'preferences'">
            <PreferencesPane />
          </template>

          <template v-if="tab === 'domain'">
            <DomainPane
              :regenerating="stackBusy"
              @save="save"
              @regenerate="regenerateAfterChange"
            />
            <!-- Under the hosts file rather than in a tab of its own: it is the
                 other answer to the same question, and somebody reading "these
                 names need a line in /etc/hosts" is exactly who wants it. -->
            <DnsPane />
            <!-- The other half of "what does this proxy serve": the generated
                 routes above, and the ones the user pointed somewhere else. -->
            <RoutesPane />
            <!-- Under the proxy, because the proxy's access log is where the
                 answer to "is this project idle" comes from. -->
            <IdlePane />
          </template>

          <template v-if="tab === 'php'">
            <PhpPane @save="save" />
          </template>

          <template v-if="tab === 'servers'">
            <ServerLimitsPane @save="save" @directives-saved="(keys) => (lastSaved = keys)" />
          </template>

          <template v-if="tab === 'catalogue'">
            <CataloguePane />
          </template>

          <template v-if="tab === 'workspace'">
            <WorkspacePane
              :busy="stackBusy"
              @pick="pickWorkspace"
              @up="stack.run(stack.composeUp)"
              @restart="stack.run(stack.composeRestart)"
              @down="stack.run(stack.composeDown)"
            />
          </template>

          <template v-if="tab === 'doctor'">
            <DiagnosticsPane />
          </template>

          <template v-if="tab === 'audit'">
            <AuditPane />
          </template>

          <template v-if="tab === 'secrets'">
            <SecretsPane />
          </template>

          <template v-if="tab === 'agents'">
            <AgentsPane />
          </template>

          <template v-if="tab === 'localApi'">
            <LocalApiPane />
          </template>

          <template v-if="tab === 'tooling'">
            <ToolingPane />
          </template>

          <template v-if="tab === 'machineCommands'">
            <MachineCommandsPane />
          </template>

          <template v-if="tab === 'certificates'">
            <CertificatesPane />
          </template>

          <!-- ---- .env ------------------------------------------------------ -->

          <!-- ---- about ----------------------------------------------------- -->
          <template v-if="tab === 'about'">
            <AboutPane :updater="updater" :app-version="appVersion" />
          </template>
        </SettingsSection>
      </div>

      <!-- The pane list. On the right rather than the left: the app already has
           two rails on the left edge, and a third one would put three columns of
           navigation between the window edge and the thing being configured. -->
      <nav class="settings-nav" :class="{ 'settings-nav--rail': railOnly }">
        <v-list nav class="pa-2">
          <template v-for="(g, i) in groupedSections" :key="g.key">
            <!-- The group heading becomes the rule it was already drawing with
                 whitespace. Truncating it instead would put "Çalışma…" over
                 the icons, which is a heading that has to be guessed at. -->
            <v-divider v-if="railOnly && i" class="my-2 mx-3" />
            <v-list-subheader v-if="!railOnly" :class="i ? 'mt-3' : ''">
              {{ t(g.label) }}
            </v-list-subheader>
            <v-list-item
              v-for="s in g.items"
              :key="s.key"
              rounded="lg"
              color="primary"
              :prepend-icon="s.icon"
              :title="railOnly ? undefined : t(s.label)"
              :aria-label="railOnly ? t(s.label) : undefined"
              :active="tab === s.key"
              @click="tab = s.key"
            >
              <!-- The name, on hover, for as long as it is not on the row. A
                   tooltip beside a label that is already there is noise; in
                   place of one it is the only way to read the icon. -->
              <v-tooltip v-if="railOnly" activator="parent" location="left">
                {{ t(s.label) }}
              </v-tooltip>
              <!-- The certificate going stale is silent otherwise: the first
                 sign is a browser warning on a project that worked yesterday,
                 and nothing connects that to a settings pane. -->
              <template v-if="s.key === 'certificates' && certStale" #append>
                <v-icon
                  size="x-small"
                  color="warning"
                  icon="mdi-alert-circle"
                  :aria-label="t('certs.stale')"
                />
              </template>
            </v-list-item>
          </template>
        </v-list>
      </nav>
    </div>
  </PageLayout>
</template>

<style scoped>
.settings-layout {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  align-items: stretch;
}

.settings-scroll {
  flex: 1 1 auto;
  min-width: 0;
  overflow-y: auto;
  padding: 16px;
}

.settings-nav {
  flex: 0 0 220px;
  overflow-y: auto;
}

/* Icons only, so the width is the icon's. The class comes from `railOnly`
   rather than from a media query of its own — the labels are not hidden here,
   they were never rendered, and a second breakpoint would be a second place to
   change. */
.settings-nav--rail {
  flex: 0 0 64px;
}

/* Centred, and this is the part that has to be said out loud.
   `v-list-item` is a three-column grid — prepend, content, append — and the gap
   after the icon is not a margin but a `.v-list-item__spacer` element, 32px
   wide by default. With the label gone that spacer is still there, so the
   prepend column stays 56px inside a 48px item: the icon sits left of centre
   and hangs over the edge of its own highlight, which is exactly how the first
   attempt shipped. Zero the spacer through the variable it reads, then let the
   prepend span all three columns so "centre" means the item and not the column
   the icon happens to be in. */
.settings-nav--rail :deep(.v-list-item) {
  --v-list-prepend-gap: 0px;
  padding-inline: 0;
}

.settings-nav--rail :deep(.v-list-item__prepend) {
  grid-column: 1 / -1;
  justify-content: center;
}

/* The stale-certificate mark, which has no row left to sit at the end of. In
   the corner of the icon instead, where a badge goes. */
.settings-nav--rail :deep(.v-list-item__append) {
  position: absolute;
  inset-block-start: 2px;
  inset-inline-end: 6px;
}

/* Under about 900px the rail costs more width than it earns, so it becomes a
   strip above the pane it selects. `column-reverse` keeps the markup in reading
   order — content first — while the selector still comes first on screen. */
@media (max-width: 900px) {
  .settings-layout {
    flex-direction: column-reverse;
  }

  .settings-nav {
    flex: 0 0 auto;
  }

  .settings-nav :deep(.v-list) {
    display: flex;
    flex-wrap: wrap;
  }
}

.env-table {
  max-height: 52vh;
  overflow-y: auto;
}

.env-row {
  display: grid;
  grid-template-columns: minmax(200px, 40%) 1fr;
  gap: 12px;
  align-items: center;
  padding: 2px 0;
}

.env-value :deep(input) {
  font-size: 12px;
}
</style>
