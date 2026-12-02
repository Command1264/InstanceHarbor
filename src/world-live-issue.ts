import type { MessageId } from './i18n.ts'

// Codes the Manager returns when the core cannot be matched to a known
// Minecraft version. They describe the server's state, not a Manager failure,
// so the world tab explains them instead of using the general error text.
export function worldLiveIssueId(raw: string): MessageId | undefined {
  if (raw.includes('WorldProfileUnverified')) return 'settingsPage.worldRuleProfileUnverified'
  if (raw.includes('CoreIdentityChanged')) return 'settingsPage.worldRuleCoreChanged'
  return undefined
}
