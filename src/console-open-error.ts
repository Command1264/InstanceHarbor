import type { MessageId } from './i18n'

// "Open console" failures from console-open. The Manager reports these instead of success
// when the console window did not come up, so the user is told instead of seeing nothing.
export function consoleOpenErrorId(raw: string): MessageId | undefined {
  if (/\bConsoleViewerStarting\b/.test(raw)) return 'manager.error.consoleViewerStarting'
  if (/\bConsoleViewerUnavailable\b/.test(raw)) return 'manager.error.consoleViewerUnavailable'
  if (/\bConsoleViewerWebView2Missing\b/.test(raw)) return 'manager.error.consoleViewerWebView2Missing'
  if (/\bConsoleViewerLaunchFailed\b/.test(raw)) return 'manager.error.consoleViewerLaunchFailed'
  return undefined
}

export interface ConsoleOpenFailure { name: string; error: string }
type Translate = (id: MessageId, values?: Record<string, string>) => string

// One failure: which server, then its reason on its own line. Several: one line each.
// Each reason already says what to do, so no general advice is added (#170).
export function consoleOpenFailureMessage(t: Translate, failures: ConsoleOpenFailure[]): string {
  if (failures.length === 1) return t('app.console.failedOne', { ...failures[0] })
  return t('app.console.failed', {
    failures: failures.map(failure => t('app.console.failure', { ...failure })).join('\n'),
  })
}
