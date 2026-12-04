<script setup>
import { computed } from 'vue';
import { useTheme } from 'vuetify';
import { useI18n } from 'vue-i18n';
import { openUrl } from '@tauri-apps/plugin-opener';
import { useAppStore } from '@/stores/app';
import { useAppearanceStore } from '@/stores/appearance';
import { setLocale } from '@/i18n';
import { useShellError } from '@/composables/useShellError';
import { useStackActions } from '@/composables/useStackActions';
import ConfirmDialog from '@/components/ConfirmDialog.vue';

/**
 * The window's top bar: the wordmark, the four stack-wide actions beside it,
 * and the app's own links and switches on the far side.
 *
 * The confirmation dialog and the rebuild report are here too, because they
 * are the other two halves of the four buttons: one asks before an act, the
 * other names what it could not do.
 */
defineProps({
  /** The palette shortcut as this machine's keyboard writes it. */
  paletteKeys: { type: String, required: true },
});
const emit = defineEmits(['palette']);

const { t, locale } = useI18n();
const app = useAppStore();
const appearance = useAppearanceStore();
const theme = useTheme();

const stack = useStackActions(useShellError());
const { busy: commandLoading, busyKey: stackActionKey, pendingAct, rebuiltFailures } = stack;

// Opened through the opener plugin rather than <a href>: a webview that
// navigates away from the app has no way back.
//
// Two of these are not brand marks and cannot be: Material Design Icons
// carries no Bluesky glyph and dropped Discord's, so both fall back to a
// generic one. The Discord row named the brand glyph until the icon set was
// actually read against this file — it had not existed for two major
// versions, and a missing glyph renders as nothing at all, which is what that
// row had been rendering.
const SOCIAL = [
  { icon: 'mdi-youtube', title: 'YouTube', url: 'https://www.youtube.com/stackvo' },
  { icon: 'mdi-mastodon', title: 'Mastodon', url: 'https://fosstodon.org/@stackvo' },
  { icon: 'mdi-linkedin', title: 'LinkedIn', url: 'https://www.linkedin.com/company/stackvo' },
  { icon: 'mdi-reddit', title: 'Reddit', url: 'https://reddit.com/r/stackvo' },
  { icon: 'mdi-cloud', title: 'Bluesky', url: 'https://bsky.app/profile/stackvo' },
  { icon: 'mdi-twitter', title: 'Twitter/X', url: 'https://twitter.com/stackvo' },
  { icon: 'mdi-chat', title: 'Discord', url: 'https://discord.gg/stackvo' },
];

const LANGUAGES = [
  { value: 'tr', title: 'Türkçe' },
  { value: 'en', title: 'English' },
];

const isDark = computed(() => theme.global.current.value.dark);

// Through the store rather than straight at Vuetify: the toolbar button and the
// settings page are the same setting, and a toggle that only changed the live
// theme was forgotten on the next launch.
function toggleTheme() {
  appearance.toggleTheme(isDark.value);
}
</script>

<template>
  <v-app-bar color="primary" elevation="3">
    <v-toolbar-title class="text-h4 app-title">
      <span class="font-weight-bold">Stack</span><span class="font-weight-light">Vo</span>
    </v-toolbar-title>

    <v-defaults-provider :defaults="{ VBtn: { variant: 'text', density: 'comfortable' } }">
      <!-- Stack-wide actions, next to the identity they act on behalf of:
           these operate on everything, so they live in the global bar rather
           than the navigation drawer. -->
      <v-divider vertical class="mx-4 my-3"></v-divider>
      <!-- `title` was the browser's own tooltip: a different shape, a
           different delay and a different place from every other hint in
           this application, and on a disabled button it does not appear at
           all — which is exactly when "why can I not press this" is asked.
           `aria-label` keeps the accessible name that `title` was quietly
           providing.

           `icon` as a bare flag with the glyph in the slot. Vuetify reads
           `icon="mdi-…"` only while the default slot is empty, and a tooltip
           *is* slot content — the prop form renders a blank button and
           nothing complains. `button-icons.spec.js` holds that rule. -->
      <v-btn
        icon
        variant="elevated"
        elevation="0"
        color="success"
        class="mr-2"
        :aria-label="t('quickActions.startAll')"
        :disabled="commandLoading || !app.engineUp"
        :loading="stackActionKey === 'start'"
        @click="stack.ask('start')"
      >
        <v-icon>mdi-play-circle-outline</v-icon>
        <v-tooltip activator="parent" location="bottom">
          {{ t('quickActions.startAll') }}
        </v-tooltip>
      </v-btn>
      <v-btn
        icon
        variant="elevated"
        elevation="0"
        color="error"
        class="mr-2"
        :aria-label="t('quickActions.stopAll')"
        :disabled="commandLoading || !app.engineUp"
        :loading="stackActionKey === 'stop'"
        @click="stack.ask('stop')"
      >
        <v-icon>mdi-stop-circle-outline</v-icon>
        <v-tooltip activator="parent" location="bottom">
          {{ t('quickActions.stopAll') }}
        </v-tooltip>
      </v-btn>
      <v-btn
        icon
        variant="elevated"
        elevation="0"
        color="warning"
        :aria-label="t('quickActions.restart')"
        :disabled="commandLoading || !app.engineUp"
        :loading="stackActionKey === 'restart'"
        @click="stack.ask('restart')"
      >
        <v-icon>mdi-restart</v-icon>
        <v-tooltip activator="parent" location="bottom">
          {{ t('quickActions.restart') }}
        </v-tooltip>
      </v-btn>
      <!-- The fourth stack action, and the one that changes an image rather
           than a container. Last of the four because it is the slowest and
           the least reversible-looking: restart takes seconds, this takes as
           long as the builds do. The result names any project that failed
           rather than counting them — the console has the output, this has
           the list. -->
      <v-btn
        icon
        variant="elevated"
        elevation="0"
        color="info"
        class="ml-2"
        :aria-label="t('quickActions.rebuildAll')"
        :disabled="commandLoading || !app.engineUp"
        :loading="stackActionKey === 'rebuild'"
        data-test="rebuild-all"
        @click="stack.ask('rebuild')"
      >
        <v-icon>mdi-hammer-wrench</v-icon>
        <v-tooltip activator="parent" location="bottom">
          {{ t('quickActions.rebuildAll') }}
        </v-tooltip>
      </v-btn>

      <v-spacer />

      <!-- Labelled with its own keys rather than an icon alone: a magnifier
           in a toolbar is read as "search this page", which is not what this
           does. -->
      <!-- The one button in the bar that is not round, and it has to line up
           with the ones that are. Vuetify gives an icon button
           `--v-btn-height + 4px` at comfortable density and a text button
           plain `--v-btn-height`, so this sat four pixels shorter than its
           neighbours and read as slightly sunken. -->
      <!-- The keys are the visible text, so they are in the name as well:
           a widget whose visible text is not part of its accessible name
           fails WCAG 2.5.3 (axe `label-content-name-mismatch`, serious,
           on by default since axe-core 4.14) — somebody who speaks "click
           ⌘K" at the thing they can see would be ignored. -->
      <v-btn
        variant="tonal"
        elevation="0"
        class="mr-2 bar-pill"
        prepend-icon="mdi-console-line"
        :aria-label="`${t('palette.title')} ${paletteKeys}`"
        @click="emit('palette')"
      >
        {{ paletteKeys }}
        <v-tooltip activator="parent" location="bottom">{{ t('palette.title') }}</v-tooltip>
      </v-btn>
      <v-btn
        icon
        variant="tonal"
        elevation="0"
        class="mr-2"
        :aria-label="t('app.documentation')"
        @click="openUrl('https://stackvo.github.io/stackvo')"
      >
        <v-icon>mdi-book-open-variant</v-icon>
        <v-tooltip activator="parent" location="bottom">{{ t('app.documentation') }}</v-tooltip>
      </v-btn>
      <v-btn
        icon
        variant="tonal"
        elevation="0"
        class="mr-2"
        aria-label="GitHub"
        @click="openUrl('https://github.com/stackvo/stackvo')"
      >
        <v-icon>mdi-github</v-icon>
        <v-tooltip activator="parent" location="bottom">GitHub</v-tooltip>
      </v-btn>
      <v-btn
        icon
        variant="tonal"
        elevation="0"
        class="mr-2"
        :aria-label="t('app.buyMeCoffee')"
        @click="openUrl('https://buymeacoffee.com/fahrettinaksoy')"
      >
        <v-icon>mdi-coffee</v-icon>
        <v-tooltip activator="parent" location="bottom">{{ t('app.buyMeCoffee') }}</v-tooltip>
      </v-btn>

      <v-menu>
        <template #activator="{ props }">
          <v-btn
            icon
            variant="tonal"
            elevation="0"
            v-bind="props"
            :aria-label="t('app.socialMedia')"
          >
            <v-icon>mdi-share-variant</v-icon>
            <v-tooltip activator="parent" location="bottom">{{ t('app.socialMedia') }}</v-tooltip>
          </v-btn>
        </template>
        <v-list class="px-2 py-2">
          <v-list-item v-for="s in SOCIAL" :key="s.title" @click="openUrl(s.url)">
            <template #prepend
              ><v-icon>{{ s.icon }}</v-icon></template
            >
            <v-list-item-title>{{ s.title }}</v-list-item-title>
          </v-list-item>
        </v-list>
      </v-menu>

      <v-divider vertical class="mx-4 my-3"></v-divider>

      <v-menu location="bottom end">
        <template #activator="{ props }">
          <v-btn
            icon
            variant="tonal"
            elevation="0"
            class="mr-2"
            v-bind="props"
            :aria-label="t('app.language')"
          >
            <v-icon>mdi-translate</v-icon>
            <v-tooltip activator="parent" location="bottom">{{ t('app.language') }}</v-tooltip>
          </v-btn>
        </template>
        <v-list density="compact" class="px-2 py-2">
          <v-list-item
            v-for="lang in LANGUAGES"
            :key="lang.value"
            :active="locale === lang.value"
            @click="setLocale(lang.value)"
          >
            <v-list-item-title>{{ lang.title }}</v-list-item-title>
          </v-list-item>
        </v-list>
      </v-menu>

      <v-btn
        icon
        variant="tonal"
        elevation="0"
        class="mr-5"
        :aria-label="t('app.toggleTheme')"
        @click="toggleTheme"
      >
        <v-icon>{{ isDark ? 'mdi-weather-sunny' : 'mdi-weather-night' }}</v-icon>
        <v-tooltip activator="parent" location="bottom">{{ t('app.toggleTheme') }}</v-tooltip>
      </v-btn>
    </v-defaults-provider>
  </v-app-bar>

  <!-- One dialog for all four stack actions. The sentence it shows is the
       caller's, because "are you sure?" is a question nobody can answer — it
       does not say what about. -->
  <ConfirmDialog
    :model-value="!!pendingAct"
    :title="t('quickActions.confirmTitle')"
    :message="pendingAct ? t(pendingAct.message) : ''"
    :confirm-text="pendingAct ? t(pendingAct.verb) : ''"
    :color="pendingAct?.color ?? 'primary'"
    @update:model-value="(v) => v || stack.cancel()"
    @confirm="stack.confirm"
  />

  <!-- Named rather than counted, and on screen rather than only in the
       console: "two failed" sends somebody to look at twenty projects. -->
  <v-snackbar
    :model-value="rebuiltFailures.length > 0"
    color="transparent"
    location="bottom"
    timeout="12000"
    @update:model-value="(v) => v || (rebuiltFailures = [])"
  >
    <v-alert
      type="warning"
      variant="elevated"
      closable
      data-test="rebuild-failed"
      @click:close="rebuiltFailures = []"
    >
      {{ t('quickActions.rebuildFailed', { names: rebuiltFailures.join(', ') }) }}
    </v-alert>
  </v-snackbar>
</template>

<style scoped>
/* Matches the icon buttons beside it. Derived from the same variable rather
   than typed as a pixel count, so a density change moves all of them together
   instead of moving the round ones and leaving this one behind. */
.bar-pill {
  height: calc(var(--v-btn-height) + 4px);
}

/* `v-toolbar-title` grows by default, which would push everything after it to
   the far side. The stack actions belong beside the logo, so the title keeps
   its natural width and an explicit spacer splits the bar instead. */
.app-title {
  flex: 0 0 auto;
}
</style>
