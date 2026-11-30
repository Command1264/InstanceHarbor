// Memory and JVM options inherit in three layers (#150): instance, then the
// global settings ("Application settings → Java and JVM"), then the built-in
// defaults. The backend (`global_jvm.rs`) merges the same way at start.
import type { Jvm } from './manager.ts'
import type { MessageId } from './i18n.ts'

export type JvmSource = 'instance' | 'global' | 'default'
export type GarbageCollector = Jvm['gc']
export interface GlobalJvm {
  minMib: number | null
  maxMib: number | null
  gc: GarbageCollector
  advanced: string[]
  defaults: { minMib: number; maxMib: number }
  revision: string
}
export interface JvmLayer { minMib: number | null; maxMib: number | null; gc: GarbageCollector; advanced: string[] }
export interface Inherited<T> { value: T; source: JvmSource }
export interface EffectiveJvm {
  minMib: Inherited<number>
  maxMib: Inherited<number>
  gc: Inherited<GarbageCollector>
  advanced: Inherited<string[]>
}

export const BUILTIN_JVM_DEFAULTS = { minMib: 256, maxMib: 1024 } as const

function layer<T>(instance: T | null, global: T | null | undefined, fallback: T): Inherited<T> {
  if (instance !== null) return { value: instance, source: 'instance' }
  if (global !== null && global !== undefined) return { value: global, source: 'global' }
  return { value: fallback, source: 'default' }
}

/** Advanced flags are one field: an instance list replaces the global list. */
export function effectiveJvm(instance: JvmLayer, global?: Pick<GlobalJvm, 'minMib' | 'maxMib' | 'gc' | 'advanced' | 'defaults'>): EffectiveJvm {
  const defaults = global?.defaults ?? BUILTIN_JVM_DEFAULTS
  return {
    minMib: layer(instance.minMib, global?.minMib, defaults.minMib),
    maxMib: layer(instance.maxMib, global?.maxMib, defaults.maxMib),
    gc: layer(instance.gc, global?.gc, null),
    advanced: instance.advanced.length ? { value: instance.advanced, source: 'instance' }
      : global?.advanced.length ? { value: global.advanced, source: 'global' }
      : { value: [], source: 'default' },
  }
}

/** The arguments the backend puts on the command line, for display. */
export function jvmArguments(effective: EffectiveJvm): string[] {
  const gc = effective.gc.value
  return [
    `-Xms${effective.minMib.value}m`,
    `-Xmx${effective.maxMib.value}m`,
    ...(gc ? [{ g1: '-XX:+UseG1GC', parallel: '-XX:+UseParallelGC', serial: '-XX:+UseSerialGC' }[gc]] : []),
    ...effective.advanced.value,
  ]
}

export function advancedLines(text: string): string[] {
  return text.split(/\r?\n/).map(line => line.trim()).filter(Boolean)
}

export interface MemoryConflict { min: number; minSource: JvmSource; max: number; maxSource: JvmSource }

/** `InvalidJvmMemory:min=2048@instance,max=1024@global` from the backend. */
export function memoryConflict(raw: string): MemoryConflict | undefined {
  const match = raw.match(/InvalidJvmMemory:min=(\d+)@(instance|global|default),max=(\d+)@(instance|global|default)/)
  if (!match) return
  return { min: Number(match[1]), minSource: match[2] as JvmSource, max: Number(match[3]), maxSource: match[4] as JvmSource }
}

/** `JvmProbeFailed:[-Xms256m -Xmx1024m]:…`: the arguments Java was probed with. */
export function probedArguments(raw: string): string | undefined {
  return raw.match(/JvmProbeFailed:\[([^\]]*)\]/)?.[1]
}

type Translate = (id: MessageId, values?: Record<string, string | number>) => string

/** Memory and probe errors with the merged values; other errors return undefined. */
export function jvmErrorText(raw: string, t: Translate): string | undefined {
  const conflict = memoryConflict(raw)
  if (conflict) {
    return t('manager.error.invalidJvmMemoryMerged', {
      min: conflict.min, minSource: t(`jvm.source.${conflict.minSource}`),
      max: conflict.max, maxSource: t(`jvm.source.${conflict.maxSource}`),
    })
  }
  const args = probedArguments(raw)
  if (args !== undefined) return t('manager.error.jvmProbeFailedArguments', { args })
}
