import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { translate } from './i18n.ts'
import { worldLiveIssueId } from './world-live-issue.ts'

const read = path => readFileSync(new URL(path, import.meta.url), 'utf8')
const fallback = ['zh-TW', 'en'].map(language => translate(language, 'manager.error.fallback'))

test('an unverified core explains why game rules cannot be edited, not a Manager failure', () => {
  for (const raw of ['WorldProfileUnverified', 'ManagerError: WorldProfileUnverified']) {
    const id = worldLiveIssueId(raw)
    assert.equal(id, 'settingsPage.worldRuleProfileUnverified')
    const texts = ['zh-TW', 'en'].map(language => translate(language, id))
    assert.match(texts[0], /核心與 Minecraft 版本尚未核對/)
    assert.match(texts[1], /core and Minecraft version are not verified/i)
    for (const text of texts) assert.ok(!fallback.includes(text))
  }
})

test('a changed core asks for a new core check', () => {
  const id = worldLiveIssueId('CoreIdentityChanged')
  assert.equal(id, 'settingsPage.worldRuleCoreChanged')
  assert.match(translate('zh-TW', id), /核心檔案已變更/)
  assert.match(translate('en', id), /core file changed/i)
})

test('other failures keep the general error path', () => {
  assert.equal(worldLiveIssueId('ManagerUnavailable'), undefined)
  assert.equal(worldLiveIssueId(''), undefined)
})

test('the world tab shows these states as a status hint, not a red alert', () => {
  const page = read('./SettingsPage.vue')
  assert.match(page, /worldLiveIssueId\(rawError\(failure\)\)/)
  assert.match(page, /<p v-if="worldLiveNotice" class="hint" role="status">\{\{ worldLiveNotice \}\}<\/p>/)
})

test('saving world settings with an unverified core uses the same explanation', () => {
  const manager = read('./manager.ts')
  assert.match(manager, /const worldIssue = worldLiveIssueId\(raw\)\s*\n\s*if \(worldIssue\) return tr\(worldIssue\)/)
})

// #166: an unlisted core still gets its settings, with a warning in place of the block.
test('the world tab warns when the core version comes from the JAR itself', () => {
  const page = read('./SettingsPage.vue')
  assert.match(page, /<p v-if="world\?\.coreUnverified" class="notice" role="note">\{\{ t\('settingsPage\.worldCoreUnverified'\) \}\}<\/p>/)
  assert.match(read('./policy-settings.ts'), /coreUnverified\?: boolean/)
  assert.match(translate('zh-TW', 'settingsPage.worldCoreUnverified'), /未通過內建清單核對/)
  assert.match(translate('en', 'settingsPage.worldCoreUnverified'), /not in the built-in list/)
})
