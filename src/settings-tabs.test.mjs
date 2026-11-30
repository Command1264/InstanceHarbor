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
  assert.match(page, /:aria-current="tab===item\.id\?'page':undefined" @click="switchTab\(item\.id\)"/)
  assert.doesNotMatch(page, /'creation'/, 'the creation tab is merged into Server folders')
})

test('Server folders saves the managed folders and the new server location separately (#151)', () => {
  const page = read('./SettingsPage.vue')
  // The page footer would be ambiguous between the two blocks, so each block has its own actions.
  assert.match(page, /<div v-if="tab!=='cache' && tab!=='scan'" class="settings-footer">/)
  const scan = page.slice(page.indexOf(`<template v-else-if="tab==='scan'">`), page.indexOf(`<template v-else-if="tab==='global-java'">`))
  assert.match(scan, /class="settings-footer section-actions"[\s\S]*@click="reset"[\s\S]*@click="save\(\)"/)
  assert.match(scan, /<CreationDefaultsSection ref="creationSection"[\s\S]*@dirty="creationDirty=\$event" @saving="creationSaving=\$event"/)
  // Either block's unsaved draft asks before leaving, and discarding resets both.
  assert.match(page, /const pageDirty=computed\(\(\)=>dirty\.value \|\| \(tab\.value==='scan' && creationDirty\.value\)\)/)
  assert.match(page, /function switchTab\(next:Tab\)\{if\(busy\.value\|\|next===tab\.value\)return;if\(pageDirty\.value\)/)
  assert.match(page, /function requestClose\(\)\{if\(busy\.value\)return;if\(pageDirty\.value\)/)
  assert.match(page, /function discardAndContinue\(\)\{reset\(\);creationSection\.value\?\.reset\(\);/)
  const section = read('./components/CreationDefaultsSection.vue')
  assert.match(section, /manage<CreationDefaults>\(\['creation-defaults'\]/)
  assert.match(section, /manage<CreationDefaults>\(\['save-creation-defaults', JSON\.stringify\(\{\s*parent: parent\.value\.trim\(\) \|\| null, revision: saved\.value\.revision,/)
  assert.match(section, /defineExpose\(\{ reset \}\)/)
})

test('messages point to the renamed settings tabs (#151)', () => {
  const sources = [read('./i18n.ts'), ...readdirSync(new URL('./messages/', import.meta.url)).map(name => read('./messages/' + name))]
  const old = /應用程式設定\s*(?:→|」→「)\s*(?:全域 Java|管理資料夾|建立實例)|settings → (?:Global Java|Manage(?:d|ment) folders|Creating instances)/i
  for (const source of sources) assert.doesNotMatch(source, old)
  const docs = read('../docs/development.md')
  assert.doesNotMatch(docs, old)
  assert.match(docs, /\| 伺服器預設 \| Java 與 JVM、初始化預設、測試管理員 \|/)
})
