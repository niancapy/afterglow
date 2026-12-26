import * as React from "react"
import { cn } from "cn"

export type InputProps = React.ComponentProps<"input">

function Input({ className, type, ...props }: InputProps) {
  return (
    <input
      type={type}
      data-slot="input"
      className={cn(
        "h-9 w-full min-w-0 rounded-[var(--radius-sm)] border border-[var(--border-input)] bg-[var(--surface-elevated)] px-3 py-1.5 text-[length:var(--text-callout)] text-foreground shadow-[inset_0_1px_2px_rgba(0,0,0,0.03)] transition-[border-color,background-color,box-shadow] duration-150 outline-none",
        "file:inline-flex file:h-7 file:border-0 file:bg-transparent file:text-[length:var(--text-callout)] file:font-medium file:text-foreground",
        "placeholder:text-[color:var(--text-tertiary)]",
        "hover:border-[var(--separator-strong)]",
        "focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/25",
        "disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50",
        "aria-invalid:border-destructive aria-invalid:ring-[3px] aria-invalid:ring-destructive/25",
        className
      )}
      {...props}
    />
  )
}

export { Input }
