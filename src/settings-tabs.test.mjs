import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { test } from 'node:test'
import { translate } from './i18n.ts'

const both = id => [translate('zh-TW', id), translate('en', id)]

const read = path => readFileSync(new URL(path, import.meta.url), 'utf8')

test('application settings are grouped in the confirmed order (#151)', () => {
  const page = read('./SettingsPage.vue')
  const block = page.match(/const appTabGroups[^=]*=\[([\s\S]*?)\n\]/)
  assert.ok(block, 'SettingsPage must declare appTabGroups')
  const groups = [...block[1].matchAll(/\{id:'([^']+)',label:'([^']+)',tabs:\[(.*?)\]\}/g)]
    .map(([, id, label, tabs]) => ({ id, label, tabs: [...tabs.matchAll(/id:'([^']+)'/g)].map(match => match[1]) }))
  assert.deepEqual(groups.map(group => [group.label, group.tabs]), [
    ['settings.group.general', ['appearance']],
    ['settings.group.serverDefaults', ['global-java', 'initialization', 'test-admins']],
    ['settings.group.foldersAndCores', ['scan', 'cores']],
    ['settings.group.maintenance', ['cache']],
    ['settings.group.about', ['about']],
  ])
  assert.deepEqual(groups.map(group => both(group.label)), [
    ['一般', 'General'], ['伺服器預設', 'Server defaults'], ['伺服器資料夾與核心', 'Server folders and cores'],
    ['維護', 'Maintenance'], ['關於', 'About'],
  ])
  assert.deepEqual(both('management.globalJava'), ['Java 與 JVM', 'Java and JVM'])
  assert.deepEqual(both('settings.scan'), ['伺服器資料夾', 'Server folders'])
  // Each heading names its group for screen readers, and the current tab keeps aria-current.
  assert.match(page, /role="group" :aria-labelledby="'settings-group-'\+group\.id"/)
  assert.match(page, /:aria-current="tab===item\.id\?'page':undefined" :data-label="t\(item\.label\)" @click="switchTab\(item\.id\)"/)
  // The side list is as wide as its bold labels, so selecting a tab never changes where a label wraps.
  const css = read('./app.css')
  assert.match(css, /\.settings-layout\{[^}]*grid-template-columns:minmax\(155px,max-content\) minmax\(0,1fr\)/)
  assert.match(css, /\.settings-nav button\[data-label\]::after\{content:attr\(data-label\);[^}]*font-weight:600\}/)
  assert.doesNotMatch(page, /'creation'/, 'the creation tab is merged into Server folders')
})

test('Server folders saves both blocks through the shared footer (#151)', () => {
  const page = read('./SettingsPage.vue')
  // Like every other tab, the footer's Restore and Save cover the whole tab.
  assert.match(page, /<div v-if="tab!=='cache'" class="settings-footer">/)
  assert.doesNotMatch(page, /section-actions|CreationDefaultsSection/)
  // One draft holds both blocks, so leaving with either change asks first and Restore resets both.
  assert.match(page, /tab\.value==='scan'\?\{scan:scanPaths\(\),creation:creationParent\.value\.trim\(\)\}:null/)
  assert.match(page, /tab\.value==='scan' && scan\.value\)\{showScan\(scan\.value\);scanIssues\.value=\{\};if\(savedCreation\.value\)showCreation\(savedCreation\.value\)\}/)
  assert.match(page, /Promise\.all\(\[manage<ScanSnapshot>\(\['scan-policy'\],origin\),manage<CreationDefaults>\(\['creation-defaults'\],origin\)\]\)/)
  // Only changed managed folders go through the scope confirmation; the default location alone saves directly.
  assert.match(page, /if\(scanDirty\.value\)\{\s*if\(!confirmScope\)\{await prepareScopeSave\(\);return\}/)
  assert.match(page, /if\(scanDirty\.value && scopePlan\.value\)\{[\s\S]*?scopeSaved=true[\s\S]*?if\(creationDirty\.value && savedCreation\.value\)\{[\s\S]*?'save-creation-defaults'/)
  // A failed default location after saved managed folders reports a partial save and keeps only its own draft.
  assert.match(page, /if\(scopeSaved && baseline\.value\)baseline\.value=JSON\.stringify\(\{\.\.\.JSON\.parse\(baseline\.value\),scan:scanPaths\(\)\}\)/)
  assert.match(page, /scopeSaved\?t\('settingsPage\.partialSavedFolders'\)/)
  assert.deepEqual(both('settingsPage.partialSavedFolders'), [
    '管理資料夾已儲存，新伺服器的預設位置仍在草稿中',
    'The managed folders were saved. The default location for new servers is still a draft.',
  ])
})

test('messages point to the renamed settings tabs (#151)', () => {
  const sources = [read('./i18n.ts'), ...readdirSync(new URL('./messages/', import.meta.url)).map(name => read('./messages/' + name))]
  const old = /應用程式設定\s*(?:→|」→「)\s*(?:全域 Java|管理資料夾|建立實例)|settings → (?:Global Java|Manage(?:d|ment) folders|Creating instances)/i
  for (const source of sources) assert.doesNotMatch(source, old)
  const docs = read('../docs/development.md')
  assert.doesNotMatch(docs, old)
  assert.match(docs, /\| 伺服器預設 \| Java 與 JVM、初始化預設、測試管理員 \|/)
})
