import type { MessageId } from './i18n'

type Translate = (id: MessageId, values?: Record<string, string | number>) => string

/** Where the names of a shared core are (#156): servers in the list, rebuild archives and other folders. */
export type SharedCoreNames = { sharedUsers?: number; sharedArchived?: number; sharedElsewhere?: number }

/** The detail panel line, or undefined when no server in the list uses a shared core. */
export function sharedCoreText(core: SharedCoreNames | undefined, t: Translate) {
  if (!core?.sharedUsers) return undefined
  let text = t('instances.sharedCore', { count: core.sharedUsers })
  if (core.sharedArchived) text += t('instances.sharedCore.archived', { count: core.sharedArchived })
  if (core.sharedElsewhere) text += t('instances.sharedCore.elsewhere', { count: core.sharedElsewhere })
  return text
}

/** Why "Clear cache" keeps a shared core that no server uses: other names still hold its bytes. */
export function keptCoreText(item: { archived?: number; elsewhere?: number }, t: Translate) {
  const places = [
    item.archived ? t('components.cache.keptArchived', { count: item.archived }) : '',
    item.elsewhere ? t('components.cache.keptElsewhere', { count: item.elsewhere }) : '',
  ].filter(Boolean)
  return t('components.cache.kept', { places: places.join(t('components.cache.keptSeparator')) })
}
