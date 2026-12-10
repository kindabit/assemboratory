import { describe, expect, it } from 'vitest'

import {
  adjustedFrameInterval,
  FRAME_INTERVAL_MS,
  FrameScheduler,
  MAX_FRAME_INTERVAL_MS,
} from './frameScheduler'
import { ManualFrameDriver } from './__tests__/support'

describe('adjustedFrameInterval', () => {
  it('超过 12ms 临时降频，低于 6ms 再逐步恢复', () => {
    expect(adjustedFrameInterval(20, 13)).toBe(24)
    expect(adjustedFrameInterval(98, 20)).toBe(MAX_FRAME_INTERVAL_MS)
    expect(adjustedFrameInterval(40, 5)).toBe(38)
    expect(adjustedFrameInterval(34, 1)).toBe(FRAME_INTERVAL_MS)
    expect(adjustedFrameInterval(20, 12)).toBe(20)
    expect(adjustedFrameInterval(20, 6)).toBe(20)
  })
})

describe('FrameScheduler', () => {
  it('共享调度器按约 30fps 执行，每个 key 每帧最多一次', () => {
    const driver = new ManualFrameDriver()
    const scheduler = new FrameScheduler(driver)
    const calls: string[] = []

    scheduler.schedule('a', () => calls.push('a'))
    scheduler.schedule('b', () => calls.push('b'))
    expect(scheduler.frameIntervalMs).toBeCloseTo(FRAME_INTERVAL_MS)

    driver.run(0)
    expect(calls).toEqual(['a', 'b'])
    expect(driver.pendingFrames).toBe(0)

    scheduler.schedule('a', () => calls.push('a2'))
    driver.run(10)
    expect(calls).toEqual(['a', 'b'])
    expect(driver.pendingFrames).toBe(1)

    driver.run(34)
    expect(calls).toEqual(['a', 'b', 'a2'])
  })

  it('同一 key 在帧前重复 schedule 只保留最后一个回调', () => {
    const driver = new ManualFrameDriver()
    const scheduler = new FrameScheduler(driver)
    const calls: string[] = []

    scheduler.schedule('a', () => calls.push('first'))
    scheduler.schedule('a', () => calls.push('second'))
    driver.run(0)
    expect(calls).toEqual(['second'])
  })

  it('帧回调总耗时超过 12ms 后降低频率，之后逐步恢复', () => {
    const driver = new ManualFrameDriver()
    const scheduler = new FrameScheduler(driver)

    scheduler.schedule('a', () => {
      driver.nowValue += 100
    })
    driver.nowValue = 100
    driver.run(0)
    expect(scheduler.frameIntervalMs).toBeCloseTo(FRAME_INTERVAL_MS + 4)

    const slowed = scheduler.frameIntervalMs
    scheduler.schedule('a', () => undefined)
    driver.run(100)
    expect(scheduler.frameIntervalMs).toBeLessThan(slowed)
    expect(scheduler.frameIntervalMs).toBeGreaterThanOrEqual(FRAME_INTERVAL_MS)
  })

  it('unschedule 取消尚未执行的 Agent 回调', () => {
    const driver = new ManualFrameDriver()
    const scheduler = new FrameScheduler(driver)
    let called = false

    scheduler.schedule('a', () => {
      called = true
    })
    scheduler.unschedule('a')
    driver.run(0)
    expect(called).toBe(false)
  })
})
