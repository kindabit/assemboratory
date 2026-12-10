import { sendModeHint, tabModeHint } from '@/features/settings'
import type { EditorSettings } from './types'

export function sendHint(settings: EditorSettings): string {
  return sendModeHint(settings.sendMode)
}

export function tabHint(settings: EditorSettings): string {
  return tabModeHint(settings.tabMode, settings.spaceCount)
}
