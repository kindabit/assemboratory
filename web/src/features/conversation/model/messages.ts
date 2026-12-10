import type { Message } from '@/types/contract'

import { HISTORY_PAGE_SIZE } from './types'

function compareMessages(left: Message, right: Message): number {
  return left.id - right.id
}

/**
 * 按 ID 去重并升序排列。
 *
 * 已经是升序且无重复时返回原数组引用，避免无意义的重新渲染。
 * 重复 ID 保留第一次出现的对象（快照合并时旧页优先保留原对象）。
 */
export function normalizeMessages(
  messages: readonly Message[],
): readonly Message[] {
  if (messages.length < 2) {
    return messages
  }

  const seen = new Set<number>()
  const unique: Message[] = []
  let previous = Number.NEGATIVE_INFINITY
  let changed = false

  for (const message of messages) {
    if (seen.has(message.id)) {
      changed = true
      continue
    }
    seen.add(message.id)
    if (message.id < previous) {
      changed = true
    }
    previous = message.id
    unique.push(message)
  }

  if (!changed) {
    return messages
  }

  unique.sort(compareMessages)
  return unique
}

export function findMessageIndex(
  messages: readonly Message[],
  id: number,
): number {
  let low = 0
  let high = messages.length - 1
  while (low <= high) {
    const middle = (low + high) >>> 1
    const current = messages[middle]
    if (current === undefined) {
      return -1
    }
    if (current.id === id) {
      return middle
    }
    if (current.id < id) {
      low = middle + 1
    } else {
      high = middle - 1
    }
  }
  return -1
}

export function hasMessage(
  messages: readonly Message[],
  id: number,
): boolean {
  return findMessageIndex(messages, id) !== -1
}

/** 追加一条消息；已存在或已有序时尽量保留原引用。 */
export function appendMessage(
  messages: readonly Message[],
  message: Message,
): readonly Message[] {
  const last = messages[messages.length - 1]
  if (last === undefined) {
    return [message]
  }
  if (message.id > last.id) {
    return [...messages, message]
  }
  if (hasMessage(messages, message.id)) {
    return messages
  }
  return normalizeMessages([...messages, message])
}

/** 删除消息；不存在时返回原数组。 */
export function removeMessage(
  messages: readonly Message[],
  id: number,
): readonly Message[] {
  if (!hasMessage(messages, id)) {
    return messages
  }
  return messages.filter((message) => message.id !== id)
}

export interface SnapshotMessageMerge {
  readonly messages: readonly Message[]
  readonly hasMore: boolean
  readonly replaced: boolean
}

/**
 * 把快照消息合并进当前已加载列表。
 *
 * - 当前为空：直接采用快照；
 * - 与当前列表相交：说明断线/重连期间仍保留旧页，取并集并保留分页状态；
 * - 不相交：中间可能出现无法由当前游标补齐的缺口，只能替换为最新快照。
 *
 * 只有替换时才重新推断 `hasMore`；重叠合并必须保留旧页的分页状态。
 */
export function mergeSnapshotMessages(
  current: readonly Message[],
  currentHasMore: boolean,
  incoming: readonly Message[],
): SnapshotMessageMerge {
  const snapshot = normalizeMessages(incoming)

  if (current.length === 0) {
    return {
      messages: snapshot,
      hasMore: snapshot.length >= HISTORY_PAGE_SIZE,
      replaced: true,
    }
  }

  const currentIds = new Set(current.map((message) => message.id))
  let overlaps = false
  let addsMessage = false
  for (const message of snapshot) {
    if (currentIds.has(message.id)) {
      overlaps = true
    } else {
      addsMessage = true
    }
  }
  if (!overlaps) {
    return {
      messages: snapshot,
      hasMore: snapshot.length >= HISTORY_PAGE_SIZE,
      replaced: true,
    }
  }

  return {
    messages: addsMessage
      ? normalizeMessages([...current, ...snapshot])
      : current,
    hasMore: currentHasMore,
    replaced: false,
  }
}

/**
 * 历史页只在快照代次与最早消息游标都未变化时才允许插入。
 * 这里只做纯检查，真正的状态更新见 `prependHistoryToState`。
 */
export function isHistoryRequestCurrent(
  generation: number,
  currentGeneration: number,
  before: number,
  oldestMessageId: number | null,
): boolean {
  return generation === currentGeneration && before === oldestMessageId
}

/** 合并旧历史页；按 ID 去重，不改变最新一页的对象。 */
export function mergeHistoryPage(
  current: readonly Message[],
  history: readonly Message[],
): readonly Message[] {
  if (history.length === 0) {
    return current
  }
  const currentIds = new Set(current.map((message) => message.id))
  if (history.every((message) => currentIds.has(message.id))) {
    return current
  }
  return normalizeMessages([...history, ...current])
}
