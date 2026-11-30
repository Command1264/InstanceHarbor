import assert from 'node:assert/strict'
import { test } from 'node:test'
import { effectiveJvm, jvmArguments, jvmErrorText, memoryConflict, probedArguments } from './jvm-inheritance.ts'
import { translate } from './i18n.ts'

const errorText = (raw, language) => jvmErrorText(raw, (id, values) => translate(language, id, values))
const empty = { minMib: null, maxMib: null, gc: null, advanced: [] }
const global = { minMib: null, maxMib: 4096, gc: 'g1', advanced: ['-XX:MaxGCPauseMillis=100'], defaults: { minMib: 256, maxMib: 1024 } }

test('without instance or global values the built-in defaults apply (#150)', () => {
  const effective = effectiveJvm(empty)
  assert.deepEqual(jvmArguments(effective), ['-Xms256m', '-Xmx1024m'])
  assert.deepEqual([effective.minMib.source, effective.maxMib.source, effective.gc.source, effective.advanced.source],
    ['default', 'default', 'default', 'default'])
})

test('empty instance fields use the global values, filled ones win', () => {
  const effective = effectiveJvm({ ...empty, minMib: 512 }, global)
  assert.deepEqual(effective.minMib, { value: 512, source: 'instance' })
  assert.deepEqual(effective.maxMib, { value: 4096, source: 'global' })
  assert.deepEqual(effective.gc, { value: 'g1', source: 'global' })
  assert.deepEqual(jvmArguments(effective), ['-Xms512m', '-Xmx4096m', '-XX:+UseG1GC', '-XX:MaxGCPauseMillis=100'])
})

test('instance advanced flags replace the global flags instead of merging', () => {
  const effective = effectiveJvm({ ...empty, advanced: ['-XX:ConcGCThreads=2'] }, global)
  assert.deepEqual(effective.advanced, { value: ['-XX:ConcGCThreads=2'], source: 'instance' })
  assert.deepEqual(jvmArguments(effective).slice(3), ['-XX:ConcGCThreads=2'])
})

test('a merged memory conflict names the values and where they come from', () => {
  assert.deepEqual(memoryConflict('InvalidJvmMemory:min=2048@instance,max=1024@global'),
    { min: 2048, minSource: 'instance', max: 1024, maxSource: 'global' })
  assert.equal(memoryConflict('InvalidJvmMemory'), undefined)
  for (const language of ['zh-TW', 'en']) {
    const text = errorText('InvalidJvmMemory:min=2048@instance,max=1024@global', language)
    assert.match(text, /2048/)
    assert.match(text, /1024/)
    assert.ok(text.includes(translate(language, 'jvm.source.instance')), text)
    assert.ok(text.includes(translate(language, 'jvm.source.global')), text)
  }
})

test('a failed probe shows the merged arguments', () => {
  const raw = 'JvmProbeFailed:[-Xms256m -Xmx8192m -XX:+UseG1GC]:JavaProbeFailed'
  assert.equal(probedArguments(raw), '-Xms256m -Xmx8192m -XX:+UseG1GC')
  for (const language of ['zh-TW', 'en']) assert.match(errorText(raw, language), /-Xms256m -Xmx8192m -XX:\+UseG1GC/)
})

test('the settings page reads and saves the global JVM options beside the instance fields', async () => {
  const { readFileSync } = await import('node:fs')
  const page = readFileSync(new URL('./SettingsPage.vue', import.meta.url), 'utf8')
  // Application settings → Java and JVM reads both files and saves each one only when it changed.
  assert.match(page, /Promise\.all\(\[manage<GlobalJava>\(\['global-java-settings'\],origin\),manage<GlobalJvm>\(\['global-jvm-settings'\],origin\)\]\)/)
  assert.match(page, /if\(globalJavaChanged\.value\)\{[\s\S]*?'save-global-java-settings'[\s\S]*?if\(globalJvmChanged\.value && globalJvm\.value\)\{[\s\S]*?'save-global-jvm-settings'/)
  // The instance tab needs the global values to show each field's source.
  assert.match(page, /targetTab==='java' \? manage<GlobalJvm>\(\['global-jvm-settings'\],origin\)/)
  // "Restore default" became "Use global" on the four JVM fields.
  for (const field of ['jvm-min', 'jvm-max', 'jvm-gc', 'jvm-options']) {
    assert.match(page, new RegExp(`<FieldDraftActions field="${field}"[^>]*restore-kind="global"`))
  }
  for (const language of ['zh-TW', 'en']) {
    assert.notEqual(translate(language, 'settings.javaInheritField', { field: 'x' }), translate(language, 'settings.javaRestoreField', { field: 'x' }))
  }
  assert.equal(translate('zh-TW', 'settingsPage.jvmFromGlobal', { value: '1024 MiB' }), '沿用全域：1024 MiB')
})
