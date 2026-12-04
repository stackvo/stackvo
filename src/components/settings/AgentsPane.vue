<script setup>
import { onMounted } from 'vue';
import { useI18n } from 'vue-i18n';
import { useAgents } from '@/composables/useAgents';
import SettingsGroup from '@/components/SettingsGroup.vue';
import ErrorAlert from '@/components/ErrorAlert.vue';
import { useCopyTick } from '@/composables/useCopyTick';

/**
 * Registering the MCP server with the assistants on this machine.
 *
 * The pane's shape follows from what it edits. Every row writes to a file
 * belonging to another application, so each one names that file on screen —
 * not as decoration, but because the two outcomes this cannot rule out (a
 * refusal to touch a file with comments in it, and a registration somebody
 * wants to undo by hand) both end with the reader opening that exact path.
 *
 * The grant is above the list rather than inside a row, and off. It is the
 * only decision here with a consequence: `--allow-writes` hands the assistant
 * `stack_down` and `project_stop`, not just the read tools people come for. A
 * per-row toggle would ask the same question six times and get a less
 * considered answer each time.
 *
 * The two controls under the switch are what stop that from being the whole
 * decision. Naming a project removes every writing tool a project cannot bound
 * — twelve become four, and `stack_down` is not one of them — and bounds the
 * reads to that project as well. A duration ends the writing half by itself.
 * Both are rendered into the flags the entry carries, and the preview below
 * shows exactly those flags, because the file is what somebody opens six
 * months later to answer what this assistant was allowed to do.
 */
const { t } = useI18n();
const { copied, copy } = useCopyTick();

const {
  status,
  error,
  busy,
  loading,
  allowWrites,
  scope,
  minutes,
  grantArgs,
  projects,
  project,
  rulesBusy,
  ready,
  rows,
  workspaceRules,
  globalRules,
  load,
  applyRules,
  removeRules,
  install,
  remove,
} = useAgents();

/**
 * The block to paste when this cannot write the file itself.
 *
 * Built from the same values the installer would use, so what is shown and
 * what would be written cannot drift apart.
 */
function snippet(client) {
  const entry = { command: status.value.binary ?? '/path/to/stackvo-mcp' };
  if (client.id === 'vscode') entry.type = 'stdio';
  if (grantArgs.value.length) entry.args = grantArgs.value;
  if (status.value.root) entry.env = { STACKVO_ROOT: status.value.root };

  const key = client.id === 'vscode' ? 'servers' : 'mcpServers';
  return JSON.stringify({ [key]: { stackvo: entry } }, null, 2);
}

function state(client) {
  if (!client.parseable) return 'unparseable';
  if (!client.present) return 'absent';
  if (client.command && client.current) return 'registered';
  if (client.command) return 'stale';
  return 'available';
}

/** Absent, installed, or installed from an older release. */
function rulesState(row) {
  if (!row.installed) return 'absent';
  return row.current ? 'installed' : 'stale';
}

onMounted(load);

defineExpose({ snippet, state, rulesState, grantArgs });
</script>

<template>
  <ErrorAlert v-if="error" :error="error" class="mb-4" />

  <SettingsGroup
    help="settings-agents"
    icon="mdi-robot-outline"
    :title="t('settings.agents.title')"
    :description="t('settings.agents.description')"
  >
    <v-alert type="info" variant="tonal" density="comfortable" class="mb-4">
      <div class="text-body-2">{{ t('settings.agents.whatItDoes') }}</div>
      <div class="text-caption mt-2 text-medium-emphasis">
        {{ t('settings.agents.neverClobbers') }}
      </div>
    </v-alert>

    <!-- Not a warning about a failure: the binary is a separate build and
         always has been. What would be a failure is registering a path that is
         not there, which is why every button below is withheld until it is. -->
    <v-alert
      v-if="!ready && !loading"
      type="warning"
      variant="tonal"
      density="comfortable"
      class="mb-4"
    >
      <div class="text-body-2">{{ t('settings.agents.noBinary') }}</div>
      <code class="d-block mt-2 text-caption">{{ t('settings.agents.buildCommand') }}</code>
      <v-btn
        size="small"
        variant="text"
        class="mt-1"
        :prepend-icon="copied === 'build' ? 'mdi-check' : 'mdi-content-copy'"
        @click="copy(t('settings.agents.buildCommand'), 'build')"
      >
        {{ t('app.copy') }}
      </v-btn>
    </v-alert>

    <div v-if="ready" class="mb-4">
      <div class="text-caption text-medium-emphasis">{{ t('settings.agents.serverBinary') }}</div>
      <code class="text-caption">{{ status.binary }}</code>
    </div>

    <!-- The accent, like every other toggle in the application. Orange here was
         meant to mark the risk, and the sentence underneath already names it —
         a colour nothing else on the page uses reads as a warning *state* the
         switch is in rather than as the switch being on. -->
    <v-switch
      v-model="allowWrites"
      color="primary"
      density="compact"
      hide-details
      class="mb-1"
      :label="t('settings.agents.allowWrites')"
    />
    <div class="text-caption text-medium-emphasis mb-4">
      {{ t('settings.agents.allowWritesDetail') }}
    </div>

    <!-- The two limits. Both are offered whether or not the switch above is on:
         the project scope bounds what an assistant may *read* as well, which is
         a decision somebody can want without granting a single write. -->
    <div class="d-flex flex-wrap ga-4 mb-2">
      <v-select
        v-model="scope"
        :items="projects"
        :label="t('settings.agents.scopeLabel')"
        :placeholder="t('settings.agents.scopeEvery')"
        persistent-placeholder
        multiple
        chips
        closable-chips
        clearable
        density="compact"
        variant="outlined"
        hide-details
        style="min-width: 16rem"
      />
      <v-select
        v-model="minutes"
        :items="[
          { title: t('settings.agents.forever'), value: null },
          { title: t('settings.agents.minutes', { count: 30 }), value: 30 },
          { title: t('settings.agents.hours', { count: 2 }), value: 120 },
          { title: t('settings.agents.hours', { count: 8 }), value: 480 },
        ]"
        :label="t('settings.agents.lastsLabel')"
        :disabled="!allowWrites"
        density="compact"
        variant="outlined"
        hide-details
        style="min-width: 12rem"
      />
    </div>
    <div class="text-caption text-medium-emphasis mb-4">
      {{ scope.length ? t('settings.agents.scopedDetail') : t('settings.agents.unscopedDetail') }}
      <code v-if="grantArgs.length" class="ml-1">{{ grantArgs.join(' ') }}</code>
    </div>

    <v-progress-linear v-if="loading" indeterminate class="mb-2" />

    <v-list density="compact" class="bg-transparent">
      <v-list-item v-for="client in rows" :key="client.id" class="px-0">
        <template #prepend>
          <v-icon
            :icon="state(client) === 'registered' ? 'mdi-check-circle-outline' : 'mdi-application'"
            :color="
              { registered: 'success', stale: 'warning', unparseable: 'warning' }[state(client)]
            "
            class="mr-3"
          />
        </template>

        <v-list-item-title class="text-body-2">{{ client.label }}</v-list-item-title>
        <v-list-item-subtitle class="text-caption">
          {{ t(`settings.agents.state.${state(client)}`) }} — <code>{{ client.path }}</code>
        </v-list-item-subtitle>

        <template #append>
          <v-btn
            v-if="state(client) === 'registered'"
            size="small"
            variant="tonal"
            :loading="busy === client.id"
            :disabled="busy !== null && busy !== client.id"
            @click="remove(client)"
          >
            {{ t('settings.agents.remove') }}
          </v-btn>
          <v-btn
            v-else-if="state(client) !== 'unparseable'"
            size="small"
            variant="tonal"
            color="primary"
            :loading="busy === client.id"
            :disabled="!ready || (busy !== null && busy !== client.id)"
            @click="install(client)"
          >
            {{ state(client) === 'stale' ? t('settings.agents.update') : t('settings.agents.add') }}
          </v-btn>
          <v-btn
            v-else
            size="small"
            variant="text"
            :prepend-icon="copied === client.id ? 'mdi-check' : 'mdi-content-copy'"
            @click="copy(snippet(client), client.id)"
          >
            {{ t('settings.agents.copyBlock') }}
          </v-btn>
        </template>
      </v-list-item>
    </v-list>

    <div class="text-caption text-medium-emphasis mt-4">
      {{ t('settings.agents.notListed') }}
    </div>
  </SettingsGroup>

  <!-- The second half. Registering the server makes the tools reachable;
       this is what makes them used. Same help topic on purpose — a reader
       here has the same question as a reader above, one step later. -->
  <SettingsGroup
    help="settings-agents"
    icon="mdi-script-text-outline"
    :title="t('settings.agents.rules.title')"
    :description="t('settings.agents.rules.description')"
  >
    <v-alert type="info" variant="tonal" density="comfortable" class="mb-4">
      <div class="text-body-2">{{ t('settings.agents.rules.whatItDoes') }}</div>
      <div class="text-caption mt-2 text-medium-emphasis">
        {{ t('settings.agents.rules.markers') }}
      </div>
    </v-alert>

    <!-- The workspace root is the default and the only choice that works
         before a project exists, so it is an entry in the list rather than a
         cleared state of it. -->
    <v-select
      v-model="project"
      :items="[{ title: t('settings.agents.rules.workspaceRoot'), value: null }, ...projects]"
      :label="t('settings.agents.rules.writeInto')"
      density="compact"
      variant="outlined"
      hide-details
      class="mb-1"
      style="max-width: 22rem"
      @update:model-value="load"
    />
    <div class="text-caption text-medium-emphasis mb-4">
      {{ t('settings.agents.rules.writeIntoDetail') }}
    </div>

    <div class="text-overline text-medium-emphasis">
      {{ t('settings.agents.rules.scopeWorkspace') }}
    </div>
    <v-list density="compact" class="bg-transparent">
      <v-list-item v-for="row in workspaceRules" :key="`${row.id}:${row.scope}`" class="px-0">
        <template #prepend>
          <v-icon
            :icon="row.installed ? 'mdi-check-circle-outline' : 'mdi-file-document-outline'"
            :color="{ installed: 'success', stale: 'warning' }[rulesState(row)]"
            class="mr-3"
          />
        </template>

        <v-list-item-title class="text-body-2">{{ row.label }}</v-list-item-title>
        <v-list-item-subtitle class="text-caption">
          {{ t(`settings.agents.rules.state.${rulesState(row)}`) }} — <code>{{ row.path }}</code>
        </v-list-item-subtitle>

        <template #append>
          <v-btn
            v-if="row.installed"
            size="small"
            variant="text"
            :loading="rulesBusy === `${row.id}:${row.scope}`"
            :disabled="rulesBusy !== null"
            @click="removeRules(row)"
          >
            {{ t('settings.agents.remove') }}
          </v-btn>
          <v-btn
            v-if="!row.current"
            size="small"
            variant="tonal"
            color="primary"
            class="ml-2"
            :loading="rulesBusy === `${row.id}:${row.scope}`"
            :disabled="rulesBusy !== null"
            @click="applyRules(row)"
          >
            {{
              rulesState(row) === 'stale'
                ? t('settings.agents.update')
                : t('settings.agents.rules.add')
            }}
          </v-btn>
        </template>
      </v-list-item>
    </v-list>

    <div class="text-overline text-medium-emphasis mt-4">
      {{ t('settings.agents.rules.scopeGlobal') }}
    </div>
    <div class="text-caption text-medium-emphasis mb-1">
      {{ t('settings.agents.rules.globalDetail') }}
    </div>
    <v-list density="compact" class="bg-transparent">
      <v-list-item v-for="row in globalRules" :key="`${row.id}:${row.scope}`" class="px-0">
        <template #prepend>
          <v-icon
            :icon="row.installed ? 'mdi-check-circle-outline' : 'mdi-earth'"
            :color="{ installed: 'success', stale: 'warning' }[rulesState(row)]"
            class="mr-3"
          />
        </template>

        <v-list-item-title class="text-body-2">{{ row.label }}</v-list-item-title>
        <v-list-item-subtitle class="text-caption">
          {{ t(`settings.agents.rules.state.${rulesState(row)}`) }} — <code>{{ row.path }}</code>
        </v-list-item-subtitle>

        <template #append>
          <v-btn
            v-if="row.installed"
            size="small"
            variant="text"
            :loading="rulesBusy === `${row.id}:${row.scope}`"
            :disabled="rulesBusy !== null"
            @click="removeRules(row)"
          >
            {{ t('settings.agents.remove') }}
          </v-btn>
          <v-btn
            v-if="!row.current"
            size="small"
            variant="tonal"
            color="primary"
            class="ml-2"
            :loading="rulesBusy === `${row.id}:${row.scope}`"
            :disabled="rulesBusy !== null"
            @click="applyRules(row)"
          >
            {{
              rulesState(row) === 'stale'
                ? t('settings.agents.update')
                : t('settings.agents.rules.add')
            }}
          </v-btn>
        </template>
      </v-list-item>
    </v-list>
  </SettingsGroup>
</template>
