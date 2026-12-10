import { CheckCircle2, CircleAlert, X } from 'lucide-react'
import { Button } from '@/components/ui/button'

export interface ToastItem { id: number; message: string; error: boolean }

export function ToastRegion({ items, onDismiss }: { items: ToastItem[]; onDismiss(id: number): void }) {
  return <div className="toast-region" aria-live="polite">{items.map((item) => <div className={`toast ${item.error ? 'toast--error' : ''}`} key={item.id}>
    {item.error ? <CircleAlert /> : <CheckCircle2 />}
    <p>{item.message}</p>
    <Button variant="ghost" size="icon-sm" aria-label="关闭通知" onClick={() => onDismiss(item.id)}><X /></Button>
  </div>)}</div>
}
