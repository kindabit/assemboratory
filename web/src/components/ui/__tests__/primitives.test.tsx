import { describe, expect, it, vi } from 'vitest'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'

import { Button } from '../button'
import { Checkbox } from '../checkbox'
import { Dialog, DialogClose, DialogContent, DialogDescription, DialogTitle, DialogTrigger } from '../dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '../dropdown-menu'
import { RadioGroup, RadioGroupItem } from '../radio-group'
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from '../tooltip'

describe('base ui primitives', () => {
  it('opens the tooltip on hover', async () => {
    render(
      <TooltipProvider delay={0}>
        <Tooltip>
          <TooltipTrigger render={<Button aria-label="attach" />}>icon</TooltipTrigger>
          <TooltipContent>支持图片与 PDF</TooltipContent>
        </Tooltip>
      </TooltipProvider>,
    )
    await userEvent.hover(screen.getByRole('button', { name: 'attach' }))
    await waitFor(() => expect(screen.getByText('支持图片与 PDF')).toBeInTheDocument())
  })

  it('opens the dropdown menu and clicks an item', async () => {
    const onConfigure = vi.fn()
    render(
      <DropdownMenu>
        <DropdownMenuTrigger render={<Button aria-label="Agent 操作" />}>icon</DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuItem onClick={onConfigure}>配置模型与网络</DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>,
    )
    await userEvent.click(screen.getByRole('button', { name: 'Agent 操作' }))
    await userEvent.click(await screen.findByText('配置模型与网络'))
    expect(onConfigure).toHaveBeenCalledOnce()
  })

  it('toggles a checkbox', async () => {
    render(<Checkbox aria-label="自动批准" />)
    const checkbox = screen.getByRole('checkbox', { name: '自动批准' })
    expect(checkbox).not.toBeChecked()
    await userEvent.click(checkbox)
    expect(checkbox).toBeChecked()
  })

  it('selects a radio item', async () => {
    render(
      <RadioGroup aria-label="发送方式">
        <RadioGroupItem value="enter" aria-label="Enter 发送" />
        <RadioGroupItem value="ctrl-enter" aria-label="Ctrl+Enter 发送" />
      </RadioGroup>,
    )
    await userEvent.click(screen.getByRole('radio', { name: 'Ctrl+Enter 发送' }))
    expect(screen.getByRole('radio', { name: 'Ctrl+Enter 发送' })).toBeChecked()
  })

  it('opens and closes a dialog', async () => {
    render(
      <Dialog>
        <DialogTrigger render={<Button>打开对话框</Button>} />
        <DialogContent showCloseButton={false}>
          <DialogTitle>标题</DialogTitle>
          <DialogDescription>描述</DialogDescription>
          <DialogClose render={<Button>关闭</Button>} />
        </DialogContent>
      </Dialog>,
    )
    await userEvent.click(screen.getByRole('button', { name: '打开对话框' }))
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '关闭' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
  })
})
