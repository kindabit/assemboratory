import type { ActorState } from '@/types/contract'

const ACTOR_STATE_LABELS: Record<ActorState, string> = {
  NoActor: '待命',
  Running: '运行中',
  Pausing: '正在暂停',
  Paused: '已暂停',
  Stopping: '正在停止',
  Stopped: '已停止',
}

const ACTOR_STATE_TONES: Record<ActorState, 'idle' | 'active' | 'warning'> = {
  NoActor: 'idle',
  Running: 'active',
  Pausing: 'warning',
  Paused: 'warning',
  Stopping: 'warning',
  Stopped: 'idle',
}

export function actorStateLabel(state: ActorState): string {
  return ACTOR_STATE_LABELS[state]
}

/** 状态光点的色调；与 `StatusDot` 的 tone 取值一致。 */
export function actorStateTone(state: ActorState): 'idle' | 'active' | 'warning' {
  return ACTOR_STATE_TONES[state]
}
