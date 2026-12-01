import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { translate } from './i18n.ts'
import { keptCoreText, sharedCoreText } from './shared-core.ts'

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')

test('#62: the detail panel says how many instances share the core file', () => {
  assert.equal(translate('zh-TW', 'instances.sharedCore', { count: 3 }), '共用核心：3 台使用同一份')
  assert.match(translate('en', 'instances.sharedCore', { count: 3 }), /^Shared core: 3 /)
  assert.match(read('../src-tauri/src/presentation.rs'), /core\["sharedUsers"\]/)
})

test('#62: Clear cache lists unused shared cores under their own heading', () => {
  assert.match(read('./components/CachePanel.vue'), /id: 'sharedCore', label: 'components\.cache\.sharedCore'/)
  assert.match(translate('zh-TW', 'components.cache.sharedCore'), /共用核心/)
  const backend = read('../src-tauri/src/cache_cleanup.rs')
  const categories = backend.slice(backend.indexOf('enum Category {'), backend.indexOf('}', backend.indexOf('enum Category {')))
  assert.match(categories, /SharedCore,/)
})

test('#62: the old shared-core.enabled experiment is gone', () => {
  assert.doesNotMatch(read('../src-tauri/src/windows.rs'), /shared-core\.enabled|verified_launch_jar/)
})

test('#156: the count holds registered servers; archive and other names are told apart', () => {
  const zh = (id, values) => translate('zh-TW', id, values)
  const en = (id, values) => translate('en', id, values)
  assert.equal(sharedCoreText({ sharedUsers: 3 }, zh), '共用核心：3 台使用同一份')
  assert.equal(sharedCoreText({ sharedUsers: 3, sharedArchived: 1 }, zh), '共用核心：3 台使用同一份，另有 1 份在重建封存中')
  assert.equal(sharedCoreText({ sharedUsers: 1, sharedArchived: 2, sharedElsewhere: 1 }, zh),
    '共用核心：1 台使用同一份，另有 2 份在重建封存中，另有 1 份在伺服器清單以外的資料夾')
  assert.match(sharedCoreText({ sharedUsers: 3, sharedArchived: 1 }, en), /^Shared core: 3 .*; 1 more in rebuild archives$/)
  assert.equal(sharedCoreText({ sharedArchived: 1 }, zh), undefined, 'no registered server, no line')
  assert.equal(sharedCoreText(undefined, zh), undefined)
  assert.match(read('./InstancesPage.vue'), /sharedCoreText\(/)
  const presentation = read('../src-tauri/src/presentation.rs')
  assert.match(presentation, /core\["sharedArchived"\]/)
  assert.match(presentation, /core\["sharedElsewhere"\]/)
})

test('#156: Clear cache keeps a shared core that other names still hold, and says where', () => {
  const zh = (id, values) => translate('zh-TW', id, values)
  assert.equal(keptCoreText({ archived: 1 }, zh), '另有 1 份在重建封存中。刪除這些檔案前無法釋放空間，因此不清除。')
  assert.equal(keptCoreText({ archived: 1, elsewhere: 2 }, zh),
    '另有 1 份在重建封存中，另有 2 份在伺服器清單以外的資料夾。刪除這些檔案前無法釋放空間，因此不清除。')
  assert.match(read('./components/CachePanel.vue'), /keptCoreText\(/)
  assert.match(read('./cache-cleanup.ts'), /'kept'/)
  assert.match(read('../src-tauri/src/cache_cleanup.rs'), /State::Kept/)
})
