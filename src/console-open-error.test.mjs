import assert from 'node:assert/strict'
import { test } from 'node:test'
import { translate } from './i18n.ts'
import { consoleOpenErrorId } from './console-open-error.ts'

test('a console window that did not come up maps to its own message', () => {
  assert.equal(consoleOpenErrorId('ConsoleViewerStarting'), 'manager.error.consoleViewerStarting')
  assert.equal(consoleOpenErrorId('ConsoleViewerUnavailable'), 'manager.error.consoleViewerUnavailable')
  assert.equal(consoleOpenErrorId('ConsoleViewerLaunchFailed (Access is denied. (os error 5))'),
    'manager.error.consoleViewerLaunchFailed')
  assert.equal(consoleOpenErrorId('ConsoleTabLimit'), undefined)
})

test('a console program that Windows refused to start names antivirus and policy', () => {
  assert.match(translate('zh-TW', 'manager.error.consoleViewerLaunchFailed'), /防毒/)
  assert.match(translate('en', 'manager.error.consoleViewerLaunchFailed'), /antivirus/)
})

test('the console window messages tell the user what to do in both languages', () => {
  for (const language of ['zh-TW', 'en']) {
    const starting = translate(language, 'manager.error.consoleViewerStarting')
    const unavailable = translate(language, 'manager.error.consoleViewerUnavailable')
    assert.notEqual(starting, 'manager.error.consoleViewerStarting')
    assert.notEqual(unavailable, 'manager.error.consoleViewerUnavailable')
    assert.notEqual(starting, unavailable)
  }
  assert.match(translate('zh-TW', 'manager.error.consoleViewerUnavailable'), /開啟後台/)
  assert.match(translate('en', 'manager.error.consoleViewerUnavailable'), /Open console/)
})
