import * as React from "react"
import { cn } from "cn"
import { Icon, type IconName } from "./icon"

export type ListValueTone = "default" | "ember" | "success" | "warning" | "destructive"

const valueToneClasses: Record<ListValueTone, string> = {
  default: "text-[color:var(--text-secondary)]",
  ember: "font-semibold text-[color:var(--accent-ember-text)]",
  success: "text-[color:var(--semantic-success)]",
  warning: "text-[color:var(--semantic-warning)]",
  destructive: "text-[color:var(--semantic-destructive)]",
}

export interface ListGroupProps extends Omit<React.ComponentProps<"section">, "title"> {
  title?: React.ReactNode
  headerAction?: React.ReactNode
  footer?: React.ReactNode
  cardClassName?: string
}

export function ListGroup({
  title,
  headerAction,
  footer,
  className,
  cardClassName,
  children,
  ...props
}: ListGroupProps) {
  return (
    <section
      data-slot="list-group"
      className={cn("grid min-w-0 gap-2", className)}
      {...props}
    >
      {(title || headerAction) && (
        <div className="flex items-center justify-between gap-3 px-1">
          {title && (
            <h3 className="text-[length:var(--text-footnote)] leading-[var(--leading-footnote)] font-semibold text-[color:var(--text-secondary)]">
              {title}
            </h3>
          )}
          {headerAction}
        </div>
      )}
      <div data-slot="list-card" className={cn("min-w-0", cardClassName)}>
        {children}
      </div>
      {footer && (
        <p className="px-1 text-[length:var(--text-footnote)] leading-[var(--leading-footnote)] text-[color:var(--text-secondary)]">
          {footer}
        </p>
      )}
    </section>
  )
}

export interface ListRowProps extends Omit<React.ComponentProps<"div">, "title"> {
  icon?: IconName
  leading?: React.ReactNode
  title?: React.ReactNode
  description?: React.ReactNode
  trailing?: React.ReactNode
  interactive?: boolean
  disabled?: boolean
}

export function ListRow({
  icon,
  leading,
  title,
  description,
  trailing,
  interactive = false,
  disabled = false,
  className,
  children,
  ...props
}: ListRowProps) {
  const leadingNode = leading ?? (icon ? <Icon name={icon} size={18} /> : null)
  const hasStructured =
    leadingNode !== null ||
    title !== undefined ||
    description !== undefined ||
    trailing !== undefined

  return (
    <div
      data-slot="list-row"
      data-has-leading={leadingNode !== null ? "true" : undefined}
      data-interactive={interactive ? "true" : undefined}
      data-disabled={disabled ? "true" : undefined}
      aria-disabled={disabled || undefined}
      className={cn("min-w-0", className)}
      {...props}
    >
      {hasStructured ? (
        <>
          <div className="flex min-w-0 flex-1 items-center gap-3">
            {leadingNode && (
              <span className="inline-flex size-5 shrink-0 items-center justify-center text-[color:var(--text-secondary)]">
                {leadingNode}
              </span>
            )}
            <div className="grid min-w-0 flex-1 gap-0.5">
              {title !== undefined && (
                <span className="font-medium text-foreground">{title}</span>
              )}
              {description !== undefined && (
                <span className="text-[length:var(--text-footnote)] leading-[var(--leading-footnote)] text-[color:var(--text-secondary)]">
                  {description}
                </span>
              )}
              {children}
            </div>
          </div>
          {trailing !== undefined && (
            <div className="flex shrink-0 items-center gap-2">{trailing}</div>
          )}
        </>
      ) : (
        children
      )}
    </div>
  )
}

export interface ListLinkRowProps
  extends Omit<React.ComponentProps<"button">, "title" | "type" | "value"> {
  icon?: IconName
  leading?: React.ReactNode
  title: React.ReactNode
  description?: React.ReactNode
  value?: React.ReactNode
  valueTone?: ListValueTone
  badge?: boolean
  trailing?: React.ReactNode
  showChevron?: boolean
}

export function ListLinkRow({
  icon,
  leading,
  title,
  description,
  value,
  valueTone = "default",
  badge = false,
  trailing,
  showChevron = true,
  disabled = false,
  className,
  ...props
}: ListLinkRowProps) {
  const leadingNode = leading ?? (icon ? <Icon name={icon} size={18} /> : null)

  return (
    <button
      type="button"
      data-slot="list-link-row"
      data-has-leading={leadingNode !== null ? "true" : undefined}
      disabled={disabled}
      className={cn("min-w-0", className)}
      {...props}
    >
      <span className="flex min-w-0 flex-1 items-center gap-3">
        {leadingNode && (
          <span className="inline-flex size-5 shrink-0 items-center justify-center text-[color:var(--text-secondary)]">
            {leadingNode}
          </span>
        )}
        <span className="grid min-w-0 flex-1 gap-0.5">
          <span className="truncate font-medium text-foreground">{title}</span>
          {description !== undefined && (
            <span className="truncate text-[length:var(--text-footnote)] leading-[var(--leading-footnote)] text-[color:var(--text-secondary)]">
              {description}
            </span>
          )}
        </span>
      </span>
      <span className="flex shrink-0 items-center gap-2">
        {badge && <span data-slot="list-badge-dot" aria-hidden="true" />}
        {value !== undefined && (
          <span
            data-slot="list-value"
            data-tone={valueTone}
            className={cn(
              "tnum text-[length:var(--text-footnote)] leading-[var(--leading-footnote)]",
              valueToneClasses[valueTone]
            )}
          >
            {value}
          </span>
        )}
        {trailing}
        {showChevron && (
          <Icon
            name="chevron-right"
            size={15}
            className="text-[color:var(--text-tertiary)]"
          />
        )}
      </span>
    </button>
  )
}
