import type { Agent } from '@/types/contract'

/** 同一时间最多打开一个对话框。 */
export type WorkspaceDialog =
  | { kind: 'create' }
  | { kind: 'presets' }
  | { kind: 'settings' }
  | { kind: 'usage' }
  | { kind: 'files'; agentId: string }
  | { kind: 'config'; agentId: string }
  | { kind: 'heartbeat'; agentId: string }
  | null

/** 布局组件用来打开对话框的动作。 */
export interface WorkspaceDialogActions {
  openCreate(): void
  openPresets(): void
  openUsage(): void
  openSettings(): void
  openFiles(agent: Agent): void
  openConfig(agent: Agent): void
  openCacheHeartbeat(agent: Agent): void
}
