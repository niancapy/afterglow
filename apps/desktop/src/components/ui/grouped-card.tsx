import * as React from "react"
import { cn } from "cn"

export interface GroupedSectionProps extends Omit<React.ComponentProps<"section">, "title"> {
  title?: React.ReactNode
  headerAction?: React.ReactNode
  footer?: React.ReactNode
}

export function GroupedSection({
  title,
  headerAction,
  footer,
  className,
  children,
  ...props
}: GroupedSectionProps) {
  return (
    <section
      data-slot="grouped-section"
      className={cn("grid gap-2 min-w-0", className)}
      {...props}
    >
      {(title || headerAction) && (
        <div className="flex items-center justify-between gap-3 px-1">
          {title && (
            <h3 className="text-[length:var(--text-title-3)] leading-[var(--leading-title-3)] font-semibold text-foreground">
              {title}
            </h3>
          )}
          {headerAction}
        </div>
      )}
      {children}
      {footer && (
        <p className="px-1 text-[length:var(--text-footnote)] leading-[var(--leading-footnote)] text-[color:var(--text-secondary)]">
          {footer}
        </p>
      )}
    </section>
  )
}

export type GroupedCardProps = React.ComponentProps<"div">

export function GroupedCard({ className, ...props }: GroupedCardProps) {
  return (
    <div
      data-slot="grouped-card"
      className={cn("min-w-0", className)}
      {...props}
    />
  )
}

export interface GroupedRowProps extends Omit<React.ComponentProps<"div">, "title"> {
  leading?: React.ReactNode
  label?: React.ReactNode
  description?: React.ReactNode
  trailing?: React.ReactNode
  interactive?: boolean
}

export function GroupedRow({
  leading,
  label,
  description,
  trailing,
  interactive = false,
  className,
  children,
  ...props
}: GroupedRowProps) {
  const hasStructuredContent = leading !== undefined || label !== undefined || description !== undefined || trailing !== undefined
  return (
    <div
      data-slot="grouped-row"
      data-interactive={interactive || undefined}
      className={cn(
        "flex min-h-11 items-center justify-between gap-3 px-4 py-2.5 text-[length:var(--text-callout)] text-foreground",
        interactive && "transition-colors duration-150 hover:bg-[var(--fill-subtle)] active:bg-[var(--fill-hover)]",
        className
      )}
      {...props}
    >
      {hasStructuredContent ? (
        <>
          <div className="flex min-w-0 flex-1 items-center gap-3">
            {leading && <span className="shrink-0 text-[color:var(--text-secondary)]">{leading}</span>}
            <div className="grid min-w-0 flex-1 gap-0.5">
              {label && <span className="font-medium text-foreground">{label}</span>}
              {description && (
                <span className="text-[length:var(--text-footnote)] leading-[var(--leading-footnote)] text-[color:var(--text-secondary)]">
                  {description}
                </span>
              )}
              {children}
            </div>
          </div>
          {trailing && <div className="shrink-0">{trailing}</div>}
        </>
      ) : (
        children
      )}
    </div>
  )
}
