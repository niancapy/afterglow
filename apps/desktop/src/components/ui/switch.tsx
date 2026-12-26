import * as React from "react"
import { cn } from "cn"

export interface SwitchProps
  extends Omit<React.ComponentProps<"input">, "type" | "role" | "size"> {
  onCheckedChange?: (checked: boolean) => void
  wrapperClassName?: string
}

export function Switch({
  className,
  wrapperClassName,
  disabled,
  onChange,
  onCheckedChange,
  ...props
}: SwitchProps) {
  function handleChange(event: React.ChangeEvent<HTMLInputElement>) {
    onChange?.(event)
    onCheckedChange?.(event.target.checked)
  }

  return (
    <span
      data-slot="switch"
      data-disabled={disabled ? "true" : undefined}
      className={cn(wrapperClassName)}
    >
      <input
        type="checkbox"
        role="switch"
        data-slot="switch-input"
        disabled={disabled}
        onChange={handleChange}
        className={cn(className)}
        {...props}
      />
      <span data-slot="switch-track" aria-hidden="true">
        <span data-slot="switch-thumb" />
      </span>
    </span>
  )
}
