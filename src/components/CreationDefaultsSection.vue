<script setup lang="ts">
// "Server folders" shows the managed folders and this default location on one tab (#151).
// Each block keeps its own draft, save, restore and conflict message, so this one stands alone.
import { computed, onUnmounted, ref, watch } from 'vue'
import { useAppLanguage } from '../i18n'
import { errorText, manage } from '../manager'
import { displayPath, type PathSeparator } from '../path-display'
import OperationButton from './OperationButton.vue'
import PathPickerButton from './PathPickerButton.vue'

type CreationDefaults = { parent: string | null; revision: string }
const props = defineProps<{ connected: boolean; pathSeparator?: PathSeparator; disabled?: boolean }>()
const emit = defineEmits<{ dirty: [boolean]; saving: [boolean]; mutating: [] }>()
const { t } = useAppLanguage()

const saved = ref<CreationDefaults>()
const parent = ref('')
const baseline = ref('')
const pickerBusy = ref(false)
const saving = ref(false)
const reading = ref(false)
const message = ref('')
const error = ref('')
const saveSucceeded = ref(false)
const failureText = ref('')
let readEpoch = 0

const dirty = computed(() => !!saved.value && parent.value.trim() !== baseline.value)
const saveFailed = computed(() => !!message.value && message.value === failureText.value)
watch(dirty, value => {
  emit('dirty', value)
  if (value && saveSucceeded.value) { saveSucceeded.value = false; message.value = '' }
}, { immediate: true })

function pathLabel(value: string) { return displayPath(value, props.pathSeparator) }
function show(snapshot: CreationDefaults) {
  saved.value = snapshot
  parent.value = snapshot.parent ? pathLabel(snapshot.parent) : ''
  baseline.value = parent.value
}

async function read(origin: 'manual' | 'background' = 'background') {
  if (!props.connected || saving.value) return
  const epoch = ++readEpoch
  const draftAtStart = parent.value
  if (origin === 'manual') reading.value = true
  try {
    const result = await manage<CreationDefaults>(['creation-defaults'], origin)
    // A reread never replaces a draft the user started meanwhile.
    if (epoch !== readEpoch || dirty.value || parent.value !== draftAtStart) return
    show(result)
    if (origin === 'manual') error.value = ''
  } catch (failure) {
    if (epoch !== readEpoch) return
    if (origin === 'manual' || !saved.value) error.value = t('settingsPage.readFailed', { reason: errorText(failure) })
    else console.error('Background settings reload failed', failure)
  } finally {
    if (epoch === readEpoch) reading.value = false
  }
}

function reset() {
  message.value = ''; error.value = ''; saveSucceeded.value = false
  if (saved.value) parent.value = baseline.value
  else void read()
}

async function save() {
  if (!saved.value || !dirty.value || saving.value || pickerBusy.value || !props.connected) return
  emit('mutating')
  emit('saving', true)
  saving.value = true; message.value = t('action.working'); error.value = ''; saveSucceeded.value = false
  readEpoch++
  try {
    show(await manage<CreationDefaults>(['save-creation-defaults', JSON.stringify({
      parent: parent.value.trim() || null, revision: saved.value.revision,
    })]))
    message.value = t('settings.saved'); saveSucceeded.value = true
  } catch (failure) {
    error.value = t('settingsPage.saveFailedReason', { reason: errorText(failure) })
    message.value = failureText.value = t('settings.saveFailed')
  } finally {
    saving.value = false
    emit('saving', false)
  }
}

function pickerFailed() { error.value = t('management.pickFailed') }
function setParent(value: string) { error.value = ''; parent.value = pathLabel(value) }

watch(() => props.connected, ready => { if (ready && !dirty.value) void read() })
onUnmounted(() => { readEpoch++; emit('dirty', false) })
void read()
defineExpose({ reset })
</script>

<template>
  <section class="settings-block" aria-labelledby="creation-defaults-heading" :aria-busy="saving">
    <h3 id="creation-defaults-heading">{{ t('settingsPage.creationHeading') }}</h3>
    <fieldset class="settings-fields" :disabled="!saved || saving || disabled">
      <div class="field">
        <label for="creation-parent">{{ t('settingsPage.creationParent') }}</label>
        <div class="editor">
          <div class="settings-path-editor">
            <input id="creation-parent" v-model.trim="parent" name="creation-parent" autocomplete="off"
              spellcheck="false" :placeholder="t('settingsPage.creationParentDefault')" aria-describedby="creation-parent-help"
              :readonly="pickerBusy">
            <PathPickerButton :current="parent || 'instances'" kind="folder" :disabled="pickerBusy"
              @picking="pickerBusy=$event" @failed="pickerFailed" @selected="setParent" />
          </div>
          <button type="button" :disabled="pickerBusy || !parent" @click="parent=''">
            {{ t('settingsPage.creationParentClear') }}
          </button>
        </div>
      </div>
      <p id="creation-parent-help" class="hint">{{ t('settingsPage.creationParentHelp') }}</p>
    </fieldset>
    <OperationButton v-if="!saved && error" :label="t('action.retryRead')" :busy-label="t('activity.loading')"
      :busy="reading" :disabled="!connected" @click="read('manual')" />
    <p v-if="error" role="alert" class="form-error">{{ error }}</p>
    <div class="settings-footer section-actions">
      <span role="status" :class="{ 'save-success': saveSucceeded, 'save-failure': saveFailed }">{{ message }}</span>
      <div class="actions">
        <button type="button" :disabled="saving || !saved || disabled" :title="t('settings.restoreTitle')" @click="reset">{{ t('action.restore') }}</button>
        <button type="button" class="primary" :disabled="saving || !connected || !saved || !dirty || pickerBusy || disabled" @click="save">{{ t('action.save') }}</button>
      </div>
    </div>
  </section>
</template>

<style scoped>
.settings-path-editor { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: .5rem; }
</style>
