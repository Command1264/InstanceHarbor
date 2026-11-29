import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { test } from 'node:test'
import { isMessageId, translate } from './i18n.ts'

const read = path => readFileSync(new URL(path, import.meta.url), 'utf8')
const exists = path => existsSync(new URL(path, import.meta.url))

// Stage 2 of #96: the recovery key is gone. tests/acceptance/verify-recovery-pin.ps1
// checks the same rules against real processes, including a run pinned by 1.1.0.
test('the recovery key modules, panel and backup script are removed', () => {
  for (const path of [
    '../src-tauri/src/recovery_keys.rs',
    '../src-tauri/src/recovery_keys/portable.rs',
    '../src-tauri/src/host_recovery.rs',
    './components/RecoveryKeyPanel.vue',
    '../scripts/manage-recovery-backup.ps1',
  ]) {
    assert.equal(exists(path), false, `${path} is removed`)
  }
})

test('no command creates, rotates, exports or restores a key', () => {
  const sources = [
    '../src-tauri/src/windows.rs',
    '../src-tauri/src/resident_manager.rs',
    '../src-tauri/src/diagnostics.rs',
    '../src-tauri/src/bin/ihctl.rs',
    '../src-tauri/src/main.rs',
    '../src-tauri/src/lib.rs',
  ].map(read).join('\n')
  for (const verb of ['recovery-key-status', 'recovery-key-rotate', 'recovery-backup-', 'host-recover', 'dispatch_recovery_backup', 'recovery_backup']) {
    assert.doesNotMatch(sources, new RegExp(verb), `${verb} is removed`)
  }
})

test('a Host no longer reads a pin and no Manager asks for key proof', () => {
  const windows = read('../src-tauri/src/windows.rs')
  assert.doesNotMatch(windows, /host_recovery|recovery_keys/)
  const pipe = read('../src-tauri/src/host_pipe.rs')
  for (const verb of ['Rebind', 'RecoverChallenge', 'RecoverProof']) {
    assert.doesNotMatch(pipe, new RegExp(verb), `${verb} is no longer sent or accepted`)
  }
  assert.doesNotMatch(read('../src-tauri/src/native_console.rs'), /host_recovery/)
})

test('a run pinned by an earlier build reports that the server must be restarted', () => {
  const pipe = read('../src-tauri/src/host_pipe.rs')
  assert.match(pipe, /"HostManagerRequired" => "HostRestartRequired"/)
  assert.match(read('./manager.ts'), /HostRestartRequired/)
  for (const id of ['activity.reason.HostRestartRequired', 'manager.error.hostRestartRequired']) {
    assert.ok(isMessageId(id), `${id} exists`)
    const zh = translate('zh-TW', id)
    const en = translate('en', id)
    assert.match(zh, /重新啟動/)
    assert.match(en, /restart/i)
  }
})

test('settings no longer have a recovery key tab', () => {
  const page = read('./SettingsPage.vue')
  assert.doesNotMatch(page, /recovery/i)
  assert.doesNotMatch(read('./i18n.ts'), /'recovery\./)
})
