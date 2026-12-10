import { render } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { createStarfield } from './createStarfield'
import { Starfield } from './Starfield'

vi.mock('./createStarfield', () => ({ createStarfield: vi.fn(() => []) }))

describe('Starfield', () => {
  it('每次挂载都换一片星空：种子不同，数量在基准值上下浮动', () => {
    // 每次挂载先掷种子，再掷数量系数。
    vi.spyOn(Math, 'random').mockReturnValueOnce(0.1).mockReturnValueOnce(0.2).mockReturnValueOnce(0.9).mockReturnValueOnce(0.8)
    render(<Starfield width={400} height={300} count={40} />)
    render(<Starfield width={400} height={300} count={40} />)

    expect(createStarfield).toHaveBeenNthCalledWith(1, expect.objectContaining({ count: 34, seed: 429496729 }))
    expect(createStarfield).toHaveBeenNthCalledWith(2, expect.objectContaining({ count: 46, seed: 3865470566 }))
  })
})
