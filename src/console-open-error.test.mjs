import assert from 'node:assert/strict'
import { test } from 'node:test'
import { translate } from './i18n.ts'
import { readFileSync } from 'node:fs'
import { consoleOpenErrorId, consoleOpenFailureMessage } from './console-open-error.ts'

test('a console window that did not come up maps to its own message', () => {
  assert.equal(consoleOpenErrorId('ConsoleViewerStarting'), 'manager.error.consoleViewerStarting')
  assert.equal(consoleOpenErrorId('ConsoleViewerUnavailable'), 'manager.error.consoleViewerUnavailable')
  assert.equal(consoleOpenErrorId('ConsoleViewerLaunchFailed (Access is denied. (os error 5))'),
    'manager.error.consoleViewerLaunchFailed')
  assert.equal(consoleOpenErrorId('ConsoleViewerWebView2Missing'), 'manager.error.consoleViewerWebView2Missing')
  assert.equal(consoleOpenErrorId('ConsoleTabLimit'), undefined)
})

test('a console program without WebView2 says to install the WebView2 Runtime (#170)', () => {
  const zh = translate('zh-TW', 'manager.error.consoleViewerWebView2Missing')
  const en = translate('en', 'manager.error.consoleViewerWebView2Missing')
  assert.match(zh, /WebView2 Runtime/)
  assert.match(zh, /安裝/)
  assert.match(en, /WebView2 Runtime/)
  assert.match(en, /[Ii]nstall/)
  assert.notEqual(zh, translate('zh-TW', 'manager.error.consoleViewerUnavailable'))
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

test('one failed console names the server and gives its reason on the next line', () => {
  for (const language of ['zh-TW', 'en']) {
    const error = translate(language, 'manager.error.consoleViewerWebView2Missing')
    const message = consoleOpenFailureMessage((id, values) => translate(language, id, values),
      [{ name: 'alpha', error }])
    const lines = message.split('\n')
    assert.equal(lines.length, 2, message)
    assert.match(lines[0], /alpha/)
    assert.equal(lines[1], error)
  }
})

test('several failed consoles each get their own line', () => {
  const message = consoleOpenFailureMessage((id, values) => translate('zh-TW', id, values),
    [{ name: 'alpha', error: 'A' }, { name: 'beta', error: 'B' }])
  assert.deepEqual(message.split('\n').slice(1), ['alpha：A', 'beta：B'])
})

test('the failure dialog keeps the line breaks of its message', () => {
  const css = readFileSync(new URL('./app.css', import.meta.url), 'utf8')
  assert.match(css, /#failure-message\{[^}]*white-space:pre-line/)
})

test('the WebView2 console message stays short', () => {
  assert.ok(translate('zh-TW', 'manager.error.consoleViewerWebView2Missing').length <= 80)
  assert.ok(translate('en', 'manager.error.consoleViewerWebView2Missing').length <= 140)
})
