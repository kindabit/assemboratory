import { SearchX } from 'lucide-react'

import { EmptyState } from '@/components/ui'

import { PageHeader } from './PageHeader'

export interface MissingPageProps {
  title: string
  description: string
  onBack(): void
  backLabel?: string
}

/** 地址有效但资源不存在时的占位页。 */
export function MissingPage({ title, description, onBack, backLabel = '返回' }: MissingPageProps) {
  return (
    <div className="m-page">
      <PageHeader title={title} onBack={onBack} backLabel={backLabel} />
      <div className="m-page__body">
        <EmptyState icon={<SearchX />} title={title} description={description} className="m-empty" />
      </div>
    </div>
  )
}
