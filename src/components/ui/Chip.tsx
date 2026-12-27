// The tag chip — a word on a row, or a button when it can be pressed (a tag that opens its menu, a filter that is on or off). It has no remove button.

import type { HTMLAttributes, ReactNode } from 'react'

import { cn } from '../../lib/utils'
import { SoftDisabledButton, type SoftDisabledButtonProps } from './SoftDisabledButton'
import './uiParts.css'

interface ChipLook {
  /** 24 px high instead of 28. */
  small?: boolean
  children: ReactNode
}

/** A word that cannot be pressed. */
type PlainChipProps = Omit<HTMLAttributes<HTMLSpanElement>, 'onClick' | 'children'> & { onClick?: undefined; selected?: undefined; testId?: string }

type PressableChipProps = Omit<SoftDisabledButtonProps, 'onClick' | 'children' | 'aria-pressed'> & {
  onClick: NonNullable<SoftDisabledButtonProps['onClick']>
  /** Defined = an on/off chip, read as pressed or not. */
  selected?: boolean
}

export type ChipProps = ChipLook & (PlainChipProps | PressableChipProps)

export function Chip({ small, className, ...props }: ChipProps) {
  const look = { 'data-small': small ? '' : undefined, className: cn('ui-chip', className) }
  if (props.onClick === undefined) {
    const { testId, onClick: _none, selected: _off, ...rest } = props
    return <span {...rest} {...look} data-testid={testId} />
  }
  const { selected, ...rest } = props
  return <SoftDisabledButton {...rest} {...look} aria-pressed={selected} />
}
