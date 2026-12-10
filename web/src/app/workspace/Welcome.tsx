import { Plus, Sparkles } from 'lucide-react'

import { LightShafts } from '@/app/atmosphere/LightShafts'
import { Starfield } from '@/app/atmosphere/Starfield'
import { Button } from '@/components/ui'

interface WelcomeProps {
  onCreate(): void
  onPresets(): void
}

/** 没有打开任何分屏时的引导页。 */
export function Welcome({ onCreate, onPresets }: WelcomeProps) {
  return (
    <div className="workspace-welcome">
      <Starfield width={2400} height={1400} count={120} />
      <LightShafts count={40} center={33} spread={24} />
      <div className="welcome-icon">
        <Sparkles aria-hidden="true" />
      </div>
      <p className="welcome-eyebrow">ASSEMBORATORY</p>
      <h2>把不同的思路，放在同一张桌面上。</h2>
      <p>创建多个独立 Agent，在同一工作区比较推理、审查代码并操作本地项目。</p>
      <div className="welcome-actions">
        <Button onClick={onCreate}>
          <Plus />
          新建 Agent
        </Button>
        <Button variant="outline" onClick={onPresets}>
          管理预设
        </Button>
      </div>
    </div>
  )
}
