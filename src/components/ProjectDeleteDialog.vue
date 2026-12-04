<script setup>
import { ref } from 'vue';
import { useI18n } from 'vue-i18n';

/**
 * Asking before a project is deleted, and whether its source files go too.
 *
 * `v-model` is the project being asked about, or null when the dialog is shut.
 * Pressing Delete closes it and emits `confirm` with the project and the
 * checkbox; the delete itself is the caller's, so the busy row and the error
 * line stay where they were.
 */
const props = defineProps({
  modelValue: { type: Object, default: null },
});
const emit = defineEmits(['update:modelValue', 'confirm']);

const { t } = useI18n();

/** Off every time: deleting source code needs an explicit opt-in, not a default. */
const deleteFiles = ref(false);

function close() {
  emit('update:modelValue', null);
}

function confirmDelete() {
  const project = props.modelValue;
  close();
  emit('confirm', project, deleteFiles.value);
  deleteFiles.value = false;
}
</script>

<template>
  <!-- Deleting source code needs an explicit opt-in, not a default. -->
  <v-dialog :model-value="!!modelValue" max-width="480" @update:model-value="close">
    <v-card v-if="modelValue">
      <v-card-item>
        <template #prepend><v-icon color="error">mdi-delete-alert-outline</v-icon></template>
        <v-card-title class="text-body-1">
          {{ t('newProject.deleteTitle', { name: modelValue.name }) }}
        </v-card-title>
      </v-card-item>
      <v-card-text>
        <p class="text-body-2 mb-1">{{ t('newProject.deleteBody') }}</p>
        <!-- The rest of what goes, named. A dialog that says only "your
             source files stay" reads as a promise that nothing else moves. -->
        <p class="text-caption text-medium-emphasis mb-3">{{ t('newProject.deleteAlso') }}</p>
        <v-checkbox
          v-model="deleteFiles"
          :label="t('newProject.deleteFiles')"
          hide-details
          color="error"
        />
      </v-card-text>
      <v-card-actions>
        <v-spacer />
        <v-btn variant="text" @click="close">{{ t('hosts.cancel') }}</v-btn>
        <v-btn color="error" variant="flat" @click="confirmDelete">
          {{ t('newProject.delete') }}
        </v-btn>
      </v-card-actions>
    </v-card>
  </v-dialog>
</template>
