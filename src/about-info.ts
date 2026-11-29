import { invoke } from '@tauri-apps/api/core'
import { ref } from 'vue'
import type { AboutInfo } from './about'

// The about information does not change while the app runs. The app reads it once at start,
// so the About page shows it from its first frame instead of adding rows when a read returns.
export const aboutInfo = ref<AboutInfo>()
let reading: Promise<AboutInfo> | undefined

export function loadAboutInfo() {
  reading ??= invoke<AboutInfo>('about_info').then(
    (info) => (aboutInfo.value = info),
    (error) => { reading = undefined; throw error },
  )
  return reading
}
