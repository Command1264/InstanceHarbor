<script setup lang="ts">
import { computed } from 'vue'
import OperationButton from './OperationButton.vue'
import { useAppLanguage } from '../i18n'
import { coreBuildText } from '../core-display'
import type { CatalogBuild, CatalogEntry, CatalogFamily } from '../core-catalog'

const family = defineModel<'' | CatalogFamily>('family', { required: true })
const version = defineModel<string>('version', { required: true })
const props = defineProps<{
  disabled: boolean
  versions?: CatalogEntry<string[]>
  build?: CatalogEntry<CatalogBuild | null>
}>()
const { t } = useAppLanguage()
const emit = defineEmits<{ retryVersions: []; retryBuild: [] }>()
const selectedUnavailable = computed(() => !!version.value && !!props.versions?.value
  && !props.versions.value.includes(version.value))
// Purpur has no release channel; its newest successful build is offered (#144).
const purpur = computed(() => family.value === 'PURPUR')
const coldVersions = computed(() => !!props.versions?.pending && props.versions.value === undefined)
const coldBuild = computed(() => !!props.build?.pending && props.build.value === undefined)
// The version list and the build line keep their place while the catalog loads, so the
// dialog does not jump: the select names the read in its first option, the build shows --.
const buildText = computed(() => {
  if (!version.value || selectedUnavailable.value || coldBuild.value || props.build?.value === undefined) return '--'
  return props.build.value ? coreBuildText(props.build.value.build)
    : t(purpur.value ? 'components.createCore.noSuccessfulBuild' : 'components.createCore.noStableBuild')
})
function changeFamily(event: Event) {
  version.value = ''
  family.value = (event.target as HTMLSelectElement).value as '' | CatalogFamily
}
</script>

<template>
  <div class="core-picker">
    <label for="create-core-source">{{ t('components.createCore.source') }}</label>
    <select id="create-core-source" name="core-source" :value="family" :disabled="disabled" @change="changeFamily">
      <option value="">{{ t('components.createCore.localJar') }}</option>
      <option value="PAPER">{{ t('components.createCore.paper') }}</option>
      <option value="FOLIA">{{ t('components.createCore.folia') }}</option>
      <option value="PURPUR">{{ t('components.createCore.purpur') }}</option>
    </select>
    <template v-if="family">
      <label for="create-core-version">{{ t('components.createCore.minecraftVersion') }}</label>
      <select id="create-core-version" v-model="version" name="core-version" :aria-busy="coldVersions || undefined"
        required :disabled="disabled || !versions?.value?.length">
        <option value="">{{ t(coldVersions ? 'components.createCore.loadingVersions' : 'components.createCore.chooseVersion') }}</option>
        <option v-if="selectedUnavailable" :value="version" disabled>{{ version }}</option>
        <option v-for="candidate in versions?.value" :key="candidate" :value="candidate">{{ candidate }}</option>
      </select>
      <p v-if="versions?.value?.length === 0" class="hint" role="status">{{ t('components.createCore.noVersions') }}</p>
      <p v-else-if="selectedUnavailable" class="form-error" role="status">{{ t('components.createCore.versionGone') }}</p>
      <div v-if="versions?.failed" class="catalog-error">
        <p class="form-error" role="status">{{ t('components.createCore.versionsFailed') }}</p>
        <OperationButton :label="t('components.createCore.retryVersions')" :busy-label="t('components.createCore.retryingVersions')" :busy="versions.manual" :disabled="disabled"
          @click="emit('retryVersions')" />
      </div>
      <p class="catalog-build" :aria-busy="coldBuild || undefined">{{ t(purpur ? 'components.createCore.latestSuccessfulBuild' : 'components.createCore.latestBuild') }} <strong>{{ buildText }}</strong></p>
      <div v-if="version && !selectedUnavailable && build?.failed" class="catalog-error">
        <p class="form-error" role="status">{{ t('components.createCore.buildFailed') }}</p>
        <OperationButton :label="t('components.createCore.retryBuild')" :busy-label="t('components.createCore.retryingBuild')" :busy="build.manual" :disabled="disabled"
          @click="emit('retryBuild')" />
      </div>
    </template>
  </div>
</template>

<style scoped>
.core-picker { display: grid; gap: .5rem; margin-block: 1rem; font-size: .875rem; }
.core-picker label { display: block; }
.catalog-build, .catalog-error p { margin: 0; }
.catalog-build strong { margin-inline-start: .25rem; }
</style>
