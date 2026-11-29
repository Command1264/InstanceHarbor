import { invoke } from '@tauri-apps/api/core'
import { ref } from 'vue'
import type { AboutInfo } from './about'

// The about information does not change while the app runs. The app reads it once at start,
// so the About page shows it from its first frame instead of adding rows when a read returns.
export const aboutInfo = ref<AboutInfo>()
let reading: Promise<AboutInfo> | undefined

// The sidebar brand shows the channel and workspace from the first frame. Each channel keeps
// its own WebView storage, so the last read names this install; the fresh read replaces it.
type Brand = Pick<AboutInfo, 'channel' | 'workspace'>
const brandKey = 'instanceharbor.brand'
export const brandInfo = ref<Brand | undefined>(cachedBrand())

function cachedBrand(): Brand | undefined {
  try {
    const value = JSON.parse(localStorage.getItem(brandKey) ?? 'null')
    return typeof value?.channel === 'string' && (value.workspace === null || typeof value.workspace === 'string')
      ? { channel: value.channel, workspace: value.workspace } : undefined
  } catch { return undefined }
}

export function loadAboutInfo() {
  reading ??= invoke<AboutInfo>('about_info').then(
    (info) => {
      aboutInfo.value = info
      brandInfo.value = { channel: info.channel, workspace: info.workspace }
      try { localStorage.setItem(brandKey, JSON.stringify(brandInfo.value)) }
      catch (error) { console.warn('Could not keep the brand name for the next start', error) }
      return info
    },
    (error) => { reading = undefined; throw error },
  )
  return reading
}
