import { describe, expect, it } from 'vitest'

import {
  appendMessage,
  mergeHistoryPage,
  mergeSnapshotMessages,
  normalizeMessages,
} from './messages'
import { HISTORY_PAGE_SIZE } from './types'
import { message, messages } from '../store/__tests__/support'

describe('消息去重与快照合并', () => {
  it('按 ID 去重并升序排列，已有序时保留原引用', () => {
    const ordered = messages({ from: 1, to: 3 })
    expect(normalizeMessages(ordered)).toBe(ordered)

    const duplicated = [
      message(2),
      message(1),
      message(2),
      message(3),
    ]
    expect(normalizeMessages(duplicated).map((item) => item.id)).toEqual([
      1, 2, 3,
    ])
  })

  it('重叠快照保留已加载旧页与分页状态', () => {
    const current = messages({ from: 21, to: 41 })
    const result = mergeSnapshotMessages(
      current,
      true,
      messages({ from: 30, to: 46 }),
    )

    expect(result.replaced).toBe(false)
    expect(result.messages.map((item) => item.id)).toEqual(
      Array.from({ length: 46 }, (_, index) => index + 1).slice(20),
    )
    expect(result.hasMore).toBe(true)
  })

  it('不相交快照替换列表，避免留下无法补齐的缺口', () => {
    const current = messages({ from: 1, to: 20 })
    const result = mergeSnapshotMessages(
      current,
      false,
      messages({ from: 41, to: 60 }),
    )

    expect(result.replaced).toBe(true)
    expect(result.messages.map((item) => item.id)).toEqual(
      messages({ from: 41, to: 60 }).map((item) => item.id),
    )
    expect(result.hasMore).toBe(true)
  })

  it('空当前列表采用快照并按页大小推断 hasMore', () => {
    const fullPage = mergeSnapshotMessages(
      [],
      false,
      messages({ from: 1, to: HISTORY_PAGE_SIZE }),
    )
    expect(fullPage.hasMore).toBe(true)

    const shortPage = mergeSnapshotMessages([], false, messages({ from: 1, to: 2 }))
    expect(shortPage.hasMore).toBe(false)
  })

  it('快照只重复已有消息时不改变数组引用', () => {
    const current = messages({ from: 1, to: 20 })
    const result = mergeSnapshotMessages(
      current,
      true,
      messages({ from: 5, to: 10 }),
    )
    expect(result.messages).toBe(current)
    expect(result.hasMore).toBe(true)
  })

  it('历史页与当前消息按 ID 去重', () => {
    const current = messages({ from: 10, to: 20 })
    const merged = mergeHistoryPage(current, messages({ from: 1, to: 12 }))
    expect(merged.map((item) => item.id)).toEqual(
      Array.from({ length: 20 }, (_, index) => index + 1),
    )
  })

  it('追加消息保持升序且重复消息不改变引用', () => {
    const current = messages({ from: 1, to: 3 })
    expect(appendMessage(current, message(4)).map((item) => item.id)).toEqual([
      1, 2, 3, 4,
    ])
    expect(appendMessage(current, message(2))).toBe(current)
  })
})
