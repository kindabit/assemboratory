import type { StatusTone } from './status-dot'

/** Agent 会话流与服务器事件流共用的连接状态。 */
export type ConnectionStatus = 'idle' | 'connecting' | 'connected' | 'reconnecting' | 'offline'

const CONNECTION_TONES: Record<ConnectionStatus, StatusTone> = {
  idle: 'idle',
  connecting: 'warning',
  connected: 'active',
  reconnecting: 'warning',
  offline: 'error',
}

const CONNECTION_LABELS: Record<ConnectionStatus, string> = {
  idle: '尚未连接',
  connecting: '正在连接',
  connected: '已连接',
  reconnecting: '正在重连',
  offline: '连接失败',
}

export function connectionTone(status: ConnectionStatus): StatusTone {
  return CONNECTION_TONES[status]
}

export function connectionLabel(status: ConnectionStatus): string {
  return CONNECTION_LABELS[status]
}
