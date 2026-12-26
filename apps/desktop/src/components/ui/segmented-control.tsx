import * as React from "react"
import { cn } from "cn"

export interface SegmentedOption<T extends string = string> {
  value: T
  label: React.ReactNode
  ariaLabel?: string
  disabled?: boolean
}

export interface SegmentedControlProps<T extends string = string> {
  options: readonly SegmentedOption<T>[]
  value: T
  onValueChange: (value: T) => void
  ariaLabel: string
  /** navigation: 使用 <nav> + aria-current="page"；selection: 使用 role="group" + aria-pressed */
  mode?: "navigation" | "selection"
  size?: "default" | "sm"
  disabled?: boolean
  className?: string
  itemClassName?: string
}

const itemSizeClasses = {
  sm: "min-h-7 px-2.5 text-[length:var(--text-footnote)]",
  default: "min-h-8 px-3 text-[length:var(--text-callout)]",
} as const

export function SegmentedControl<T extends string = string>({
  options,
  value,
  onValueChange,
  ariaLabel,
  mode = "selection",
  size = "default",
  disabled = false,
  className,
  itemClassName,
}: SegmentedControlProps<T>) {
  const items = options.map((option) => {
    const active = option.value === value
    const isDisabled = disabled || option.disabled
    return (
      <button
        key={option.value}
        type="button"
        data-slot="segmented-item"
        aria-label={option.ariaLabel}
        aria-current={mode === "navigation" && active ? "page" : undefined}
        aria-pressed={mode === "selection" ? active : undefined}
        disabled={isDisabled}
        onClick={() => onValueChange(option.value)}
        className={cn(itemSizeClasses[size], itemClassName)}
      >
        {option.label}
      </button>
    )
  })

  if (mode === "navigation") {
    return (
      <nav
        data-slot="segmented-control"
        aria-label={ariaLabel}
        className={cn(className)}
      >
        {items}
      </nav>
    )
  }

  return (
    <div
      role="group"
      data-slot="segmented-control"
      aria-label={ariaLabel}
      className={cn(className)}
    >
      {items}
    </div>
  )
}
