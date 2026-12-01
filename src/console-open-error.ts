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
