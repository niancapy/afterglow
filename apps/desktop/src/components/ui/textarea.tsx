import * as React from "react"
import { cn } from "cn"

export type TextareaProps = React.ComponentProps<"textarea">

function Textarea({ className, ...props }: TextareaProps) {
  return (
    <textarea
      data-slot="textarea"
      className={cn(
        "min-h-24 w-full min-w-0 resize-y rounded-[var(--radius-sm)] border border-[var(--border-input)] bg-[var(--surface-elevated)] px-3 py-2 text-[length:var(--text-body)] leading-[var(--leading-reading)] text-foreground shadow-[inset_0_1px_2px_rgba(0,0,0,0.03)] transition-[border-color,background-color,box-shadow] duration-150 outline-none",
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

export { Textarea }
