import { useLayoutEffect, type RefObject } from 'react'

const positions = new Map<string, number>()

/**
 * 记住滚动容器的位置，页面再次挂载（例如从对话返回列表）时恢复。
 *
 * 移动端页面切换时组件会卸载，浏览器自身的滚动恢复只管文档滚动，管不到内部容器。
 */
export function useScrollRestoration(ref: RefObject<HTMLElement | null>, key: string): void {
  useLayoutEffect(() => {
    const node = ref.current
    if (node === null) {
      return
    }
    const saved = positions.get(key)
    if (saved !== undefined) {
      node.scrollTop = saved
    }
    const remember = () => {
      positions.set(key, node.scrollTop)
    }
    node.addEventListener('scroll', remember, { passive: true })
    return () => {
      remember()
      node.removeEventListener('scroll', remember)
    }
  }, [ref, key])
}
