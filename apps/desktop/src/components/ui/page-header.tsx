import * as React from "react"
import { cn } from "cn"

export interface PageHeaderProps extends Omit<React.ComponentProps<"header">, "title"> {
  leading?: React.ReactNode
  title?: React.ReactNode
  titleSrOnly?: boolean
  headingLevel?: 1 | 2
  trailing?: React.ReactNode
  sticky?: boolean
}

export function PageHeader({
  leading,
  title,
  titleSrOnly = false,
  headingLevel = 1,
  trailing,
  sticky = false,
  className,
  children,
  ...props
}: PageHeaderProps) {
  const Heading = headingLevel === 2 ? "h2" : "h1"

  return (
    <header
      data-slot="page-header"
      data-sticky={sticky ? "true" : undefined}
      className={cn("page-header", className)}
      {...props}
    >
      {children ?? (
        <>
          <div data-slot="page-header-leading">
            {leading}
            {title !== undefined && (
              <Heading
                data-slot="page-header-title"
                className={cn(titleSrOnly && "sr-only")}
              >
                {title}
              </Heading>
            )}
          </div>
          {trailing !== undefined && (
            <div data-slot="page-header-trailing">{trailing}</div>
          )}
        </>
      )}
    </header>
  )
}
