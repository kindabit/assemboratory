import { useState } from 'react'
import { Maximize2, Minimize2 } from 'lucide-react'

import { isIOS, isStandalone, useFullscreen } from '@/mobile/viewport/useFullscreen'

import { BottomSheet } from './BottomSheet'
import { TouchIconButton } from './TouchButton'

/**
 * 全屏按钮：让页面占满整个屏幕。
 *
 * 浏览器不允许网页自行全屏时（目前主要是 iPhone 上的 Safari），改为提示
 * “添加到主屏幕”；已经以独立应用方式启动时不再显示。
 */
export function FullscreenButton() {
  const { supported, active, toggle } = useFullscreen()
  const [hintOpen, setHintOpen] = useState(false)

  if (isStandalone()) {
    return null
  }
  const showHint = !supported && isIOS()
  if (!supported && !showHint) {
    return null
  }

  return (
    <>
      <TouchIconButton
        label={active ? '退出全屏' : '全屏显示'}
        active={active}
        onClick={() => {
          if (supported) {
            toggle()
          } else {
            setHintOpen(true)
          }
        }}
      >
        {active ? <Minimize2 aria-hidden="true" /> : <Maximize2 aria-hidden="true" />}
      </TouchIconButton>
      {showHint ? (
        <BottomSheet open={hintOpen} onOpenChange={setHintOpen} title="全屏显示" description="当前浏览器不允许网页自行进入全屏。">
          <p className="m-hint-text">
            在 Safari 中点击“分享”按钮，选择“添加到主屏幕”。从主屏幕图标打开时，Assemboratory 会占满整个屏幕。
          </p>
        </BottomSheet>
      ) : null}
    </>
  )
}
