import * as React from "react"
import { cn } from "cn"
import { Icon } from "./icon"

export type SelectProps = Omit<React.ComponentProps<"select">, "size"> & {
  size?: "default" | "sm" | "lg"
  wrapperClassName?: string
}

const sizeClasses = {
  sm: "h-8 pl-2.5 pr-8 text-[length:var(--text-footnote)] rounded-[var(--radius-sm)]",
  default: "h-9 pl-3 pr-8 text-[length:var(--text-callout)] rounded-[var(--radius-sm)]",
  lg: "h-10 pl-3.5 pr-9 text-[length:var(--text-body)] rounded-[var(--radius-md)]",
} as const

function Select({
  className,
  wrapperClassName,
  size = "default",
  children,
  ...props
}: SelectProps) {
  return (
    <span className={cn("relative inline-flex w-full min-w-0 items-center", wrapperClassName)}>
      <select
        data-slot="select"
        data-size={size}
        className={cn(
          "w-full min-w-0 appearance-none border border-[var(--border-input)] bg-[var(--surface-control)] font-medium text-foreground shadow-[var(--shadow-control)] transition-[border-color,background-color,box-shadow] duration-150 outline-none",
          "hover:border-[var(--separator-strong)] hover:bg-[var(--surface-control-hover)]",
          "focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/25",
          "disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50",
          "aria-invalid:border-destructive aria-invalid:ring-[3px] aria-invalid:ring-destructive/25",
          sizeClasses[size],
          className
        )}
        {...props}
      >
        {children}
      </select>
      <Icon
        name="chevron-down"
        size={14}
        strokeWidth={1.75}
        className="pointer-events-none absolute right-2.5 text-[color:var(--text-tertiary)]"
      />
    </span>
  )
}

export { Select }
