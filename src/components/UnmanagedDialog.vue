<script setup>
import { useI18n } from 'vue-i18n';
import { useAppStore } from '@/stores/app';
import { bytes } from '@/lib/format';
import ErrorAlert from '@/components/ErrorAlert.vue';

/**
 * The unmanaged-code dialog on the projects page: folders with no
 * `stackvo.json` and sites belonging to another tool, each with the act that
 * takes it over.
 *
 * Markup only. The state is `useAdoption`, handed in whole because the page's
 * overflow menu reads the same instance — the badge counts what this lists, and
 * a folder picked from the menu opens this dialog.
 */
const props = defineProps({
  /** @type {import('vue').PropType<ReturnType<typeof import('@/composables/useAdoption').useAdoption>>} */
  adoption: { type: Object, required: true },
});

const { t } = useI18n();
const app = useAppStore();

const {
  error,
  adoptable,
  adopting,
  adoptableWithFiles,
  adoptingAll,
  adoptReport,
  importedInstalls,
  importing,
  importMove,
  unmanagedOpen,
  unmanagedCount,
  migrationFor,
  migrationBusy,
  importSite,
  adopt,
  adoptAll,
  scanCompose,
} = props.adoption;

/**
 * A passed-over folder, in the reader's language where that is possible.
 *
 * `code` and not the prose. The two skips are a closed set the backend decides,
 * and `reason` is the same thing in English for a log; a failure's reason came
 * from somewhere else entirely and there is nothing to translate it against, so
 * it is shown as it arrived — the way every other backend message in this view
 * is.
 */
function passedReason(row) {
  if (row.code === 'already_managed') return t('adopt.reason.alreadyManaged');
  if (row.code === 'empty') return t('adopt.reason.empty');
  return row.reason;
}
</script>

<template>
  <!-- Unmanaged code ---------------------------------------------------- -->
  <!-- Real code sitting in projects/ with no stackvo.json, and sites
       belonging to XAMPP or Laragon. Both are invisible everywhere else in
       the app, which is why they accumulate; the badge on the overflow
       button is what keeps them from being invisible here too. -->
  <!-- Fixed, both ways. Two accordions that each grew and shrank as they were
       opened made a window that changed size while it was being read; the
       dialog now takes one shape and its body scrolls inside it. Vuetify caps
       both against the viewport, so a short screen still gets a whole
       dialog. -->
  <v-dialog v-model="unmanagedOpen" width="820" height="560" scrollable>
    <v-card>
      <v-card-title class="d-flex align-center ga-2">
        <v-icon size="20">mdi-folder-search-outline</v-icon>
        {{ t('unmanaged.title') }}
      </v-card-title>
      <!-- Wraps. Vuetify clips a card subtitle to one line, and this one is a
           sentence: it shipped as "…ve XAMPP ya da Laragon'a …", which ends
           before it has said the second of the two things it is there to
           name. -->
      <v-card-subtitle class="text-caption pb-2 dialog-lede">
        {{ t('unmanaged.explain') }}
      </v-card-subtitle>

      <v-divider />

      <v-card-text class="pa-0">
        <!-- The same error as the page's, and deliberately the same ref: an
             import that fails while this is open would otherwise report it
             behind the dialog. -->
        <ErrorAlert :error="error" type="error" closable class="ma-2" @close="error = null" />

        <!-- Said rather than left as an empty dialog: "we looked and there
             is nothing" and "this has not run" look identical when blank.

             The "show me the XAMPP folder" actions are not repeated here:
             they sit in the overflow menu that opened this dialog, and a
             control does not become a second control by being shown twice. -->
        <div
          v-if="!unmanagedCount && !importedInstalls.length"
          class="pa-4 text-caption text-medium-emphasis"
        >
          {{ t('unmanaged.none') }}
        </div>

        <!-- Sites belonging to another tool. Same shape as the adoptable
             section below it, because it answers the same question from
             further away. -->
        <div v-if="importedInstalls.length" class="adopt-section">
          <!-- The destructive choice is a switch above the lists, off, and
               says what it does. A per-row "move" button would be a delete
               somebody reaches for while aiming at the row below.

               Once, not once per tool: it is a single setting, and a copy of
               it under every heading would read as a per-tool choice that it
               has never been. -->
          <v-switch
            v-model="importMove"
            color="warning"
            density="compact"
            hide-details
            :label="t('imports.move')"
          />
          <div class="text-caption text-medium-emphasis mb-3">
            {{ importMove ? t('imports.moveOn') : t('imports.moveOff') }}
          </div>

          <div v-for="install in importedInstalls" :key="install.path" class="adopt-group">
            <div class="section-head d-flex align-center ga-1">
              <v-icon size="small">mdi-import</v-icon>
              {{ t('imports.found', { tool: install.source, n: install.sites.length }) }}
            </div>
            <div class="text-caption text-medium-emphasis mb-2">
              {{ t('imports.explain', { path: install.path }) }}
            </div>

            <v-table density="compact" hover fixed-header class="adopt-table">
              <thead>
                <tr>
                  <th>{{ t('imports.colSite') }}</th>
                  <th>{{ t('imports.colDetected') }}</th>
                  <th>{{ t('imports.colDomain') }}</th>
                  <th>{{ t('imports.colSize') }}</th>
                  <th class="text-end">{{ t('imports.colAction') }}</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="site in install.sites" :key="site.path">
                  <td class="adopt-name">{{ site.name }}</td>

                  <td>
                    <div class="cell-chips">
                      <v-chip
                        v-if="site.detected.framework"
                        size="x-small"
                        color="success"
                        variant="tonal"
                      >
                        {{ site.detected.framework }}
                      </v-chip>
                      <v-chip v-else size="x-small" variant="tonal">
                        {{ site.detected.runtime }}
                      </v-chip>

                      <!-- Only Sail says what it needs: its compose file names
                           the services, mapped here onto this app's own
                           catalogue. The other tools do not state it, and
                           inventing it would be an import that describes
                           something nobody wrote. -->
                      <v-chip
                        v-for="service in site.services || []"
                        :key="service"
                        size="x-small"
                        color="info"
                        variant="tonal"
                        :title="t('imports.serviceHint')"
                      >
                        {{ service }}
                      </v-chip>
                    </div>
                  </td>

                  <td class="adopt-evidence">{{ site.domain || '—' }}</td>

                  <td class="adopt-evidence">
                    {{
                      site.partial
                        ? t('imports.sizeAtLeast', { size: bytes(site.bytes) })
                        : bytes(site.bytes)
                    }}
                  </td>

                  <td class="text-end">
                    <span v-if="site.taken" class="text-caption text-medium-emphasis">
                      {{ t('imports.taken') }}
                    </span>
                    <v-btn
                      v-else
                      size="x-small"
                      variant="tonal"
                      color="primary"
                      prepend-icon="mdi-import"
                      :loading="importing === site.path"
                      :disabled="!!importing || !!adopting"
                      @click="importSite(install, site)"
                    >
                      {{ t('imports.take') }}
                    </v-btn>
                  </td>
                </tr>
              </tbody>
            </v-table>
          </div>
        </div>

        <v-divider v-if="importedInstalls.length && adoptable.length" />

        <!-- No longer behind a header you have to ask for by name. There is
             one list here and it is the reason the dialog is usually opened;
             the card scrolls, so nothing below it is out of reach. -->
        <div v-if="adoptable.length" class="adopt-section">
          <div class="section-head d-flex align-center ga-1">
            <v-icon size="small">mdi-folder-search-outline</v-icon>
            {{ t('adopt.found', { n: adoptable.length }) }}
            <v-spacer />

            <!-- The park verb. Absent rather than disabled when every folder
                 in the list is empty: a button that can never do anything is
                 a question about why not. -->
            <v-btn
              v-if="adoptableWithFiles.length > 1"
              size="x-small"
              variant="tonal"
              color="primary"
              prepend-icon="mdi-folder-multiple-plus-outline"
              :loading="adoptingAll"
              :disabled="!!adopting || migrationBusy"
              @click="adoptAll"
            >
              {{ t('adopt.all', { n: adoptableWithFiles.length }) }}
            </v-btn>
          </div>

          <!-- The directory itself, named, the way the tool sections above
               name theirs. There is no fixed `projects/` to refer to: the
               tree is wherever the workspace gate was pointed, so the text
               that claimed one was describing a layout this app dropped.

               `projectsDir`, which is what Settings shows as the working
               directory and what the scan actually reads. `root` is the app's
               own state directory — `~/.stackvo` — and naming it here told
               the reader to go looking in the wrong place. -->
          <div v-if="app.workspace?.projectsDir" class="text-caption text-medium-emphasis mb-2">
            {{ t('adopt.where', { path: app.workspace.projectsDir }) }}
          </div>

          <!-- What the batch passed over, and only that. A folder that was
               already managed or holds nothing but dotfiles is an ordinary
               outcome, not a failure — but it is one the user did not ask
               for and cannot see anywhere else, so it is said once here
               rather than coloured red on the row. -->
          <v-alert
            v-if="adoptReport"
            type="info"
            variant="tonal"
            density="compact"
            class="mb-2"
            closable
            @click:close="adoptReport = null"
          >
            <div class="text-caption">
              {{ t('adopt.batchDone', { n: adoptReport.adopted }) }}
            </div>
            <div
              v-for="row in adoptReport.passed"
              :key="row.name"
              class="text-caption text-medium-emphasis"
            >
              {{ row.name }} — {{ passedReason(row) }}
            </div>
          </v-alert>

          <v-table density="compact" hover fixed-header class="adopt-table">
            <thead>
              <tr>
                <th>{{ t('adopt.colFolder') }}</th>
                <th>{{ t('adopt.colDetected') }}</th>
                <th>{{ t('adopt.colEvidence') }}</th>
                <th class="text-end">{{ t('adopt.colAction') }}</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="folder in adoptable" :key="folder.name">
                <td class="adopt-name">{{ folder.name }}</td>

                <td>
                  <v-chip
                    v-if="folder.detected.framework"
                    size="x-small"
                    color="success"
                    variant="tonal"
                  >
                    {{ folder.detected.framework }}
                  </v-chip>
                  <v-chip v-else size="x-small" variant="tonal">
                    {{ folder.detected.runtime }}
                  </v-chip>
                </td>

                <!-- The files the guess came from. A document root inferred
                     wrongly builds, starts and serves a 404 with no error
                     anywhere. -->
                <td class="adopt-evidence">
                  {{
                    folder.detected.evidence.length
                      ? t('adopt.from', { files: folder.detected.evidence.join(', ') })
                      : t('adopt.noEvidence')
                  }}
                </td>

                <td class="text-end text-no-wrap">
                  <!-- Offered only when the folder has one. It is the better
                       route when it exists: a compose file states the PHP
                       version, the domain and the services, none of which any
                       marker file does. -->
                  <v-btn
                    v-if="folder.composeFile"
                    size="x-small"
                    variant="tonal"
                    color="primary"
                    prepend-icon="mdi-file-import-outline"
                    class="mr-1"
                    :loading="migrationBusy && migrationFor === folder.name"
                    :disabled="!!adopting || migrationBusy"
                    @click="scanCompose(folder)"
                  >
                    {{ t('migrate.read') }}
                  </v-btn>

                  <v-btn
                    size="x-small"
                    variant="tonal"
                    :loading="adopting === folder.name"
                    :disabled="!!adopting || !folder.hasFiles || migrationBusy"
                    @click="adopt(folder)"
                  >
                    {{ t('adopt.action') }}
                  </v-btn>
                </td>
              </tr>
            </tbody>
          </v-table>
        </div>
      </v-card-text>

      <v-divider />

      <v-card-actions>
        <v-spacer />
        <v-btn variant="text" @click="unmanagedOpen = false">{{ t('app.close') }}</v-btn>
      </v-card-actions>
    </v-card>
  </v-dialog>
</template>

<style scoped>
/* A dialog's opening sentence is a sentence, not a label. Vuetify's subtitle
   is `white-space: nowrap` with an ellipsis, which cuts explanations mid-clause
   in a card 820px wide. */
.dialog-lede {
  white-space: normal;
  overflow: visible;
  text-overflow: clip;
  line-height: 1.4;
}

/* The two lists in the unmanaged dialog, each given the card's own padding so
   the rows line up with the title above them. Nothing bounds their height any
   more: the dialog is a fixed size and its body is what scrolls. */
.adopt-section {
  padding: 12px 16px;
}

/* One tool's sites under one heading. Spaced from the next tool rather than
   ruled off it — a rule per tool in a list of five is a table. */
.adopt-group + .adopt-group {
  margin-top: 12px;
}

/* Names a block: each tool's sites, and the adoptable folders. The migration
   review has its own copy in `ComposeMigrationDialog.vue`. */
.section-head {
  font-size: 13px;
  font-weight: 600;
  opacity: 0.82;
}

/* Each list scrolls inside itself, under a header that stays put. The dialog is
   a fixed size and holds two of these; without a bound of their own, a workspace
   with twenty stray folders pushes the second list past the bottom of the card
   and you scroll the card to find out there was a second one at all. */
.adopt-table :deep(.v-table__wrapper) {
  max-height: 260px;
}

.adopt-table :deep(th) {
  font-size: 12px;
  white-space: nowrap;
}

/* Rows are read across, not down: a name, a guess, what the guess came from.
   Compact density puts them at 32px, and this stops a long cell from making one
   row twice the height of its neighbours. */
.adopt-table :deep(td) {
  white-space: nowrap;
}

/* The runtime, the framework and whatever services a compose file named — on
   one line, in a cell that does not stretch to hold them. */
.cell-chips {
  display: flex;
  align-items: center;
  gap: 4px;
}

.adopt-name {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 13px;
  font-weight: 600;
}

/* The evidence is the part that lets someone check the guess, so it truncates
   rather than wrapping the row into two lines per folder. */
.adopt-evidence {
  font-size: 12px;
  opacity: 0.7;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 280px;
}
</style>
