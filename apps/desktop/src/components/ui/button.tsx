import * as React from "react"
import { cva, type VariantProps } from "class-variance-authority"
import { cn } from "cn"
import { Slot } from "radix-ui"

const buttonVariants = cva(
  [
    "inline-flex shrink-0 items-center justify-center gap-2 whitespace-nowrap font-medium outline-none select-none",
    "transition-[background-color,border-color,color,box-shadow,transform] duration-150",
    "focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-1 focus-visible:ring-offset-background",
    "disabled:pointer-events-none disabled:opacity-45",
    "aria-invalid:border-destructive aria-invalid:ring-[3px] aria-invalid:ring-destructive/25",
    "[&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
  ].join(" "),
  {
    variants: {
      variant: {
        default:
          "bg-primary text-primary-foreground shadow-[var(--shadow-control)] hover:bg-[var(--accent-primary-hover)] active:scale-[0.98]",
        destructive:
          "bg-destructive text-[color:var(--semantic-destructive-foreground)] shadow-[var(--shadow-control)] hover:brightness-95 active:scale-[0.98] focus-visible:ring-destructive/40",
        outline:
          "border border-[var(--border-input)] bg-[var(--surface-control)] text-foreground shadow-[var(--shadow-control)] hover:bg-[var(--surface-control-hover)] hover:border-[var(--separator-strong)] active:bg-[var(--fill-active)] active:scale-[0.98]",
        secondary:
          "bg-secondary text-secondary-foreground hover:bg-[var(--fill-hover)] active:bg-[var(--fill-active)] active:scale-[0.98]",
        ghost:
          "text-foreground hover:bg-[var(--fill-hover)] active:bg-[var(--fill-active)] active:scale-[0.98]",
        link:
          "text-[color:var(--accent-ember-text)] underline-offset-4 hover:underline",
      },
      size: {
        default: "h-9 rounded-[var(--radius-sm)] px-4 py-2 text-[length:var(--text-callout)] has-[>svg]:px-3",
        xs: "h-6 gap-1 rounded-[var(--radius-xs)] px-2 text-[length:var(--text-caption)] has-[>svg]:px-1.5 [&_svg:not([class*='size-'])]:size-3",
        sm: "h-8 gap-1.5 rounded-[var(--radius-sm)] px-3 text-[length:var(--text-callout)] has-[>svg]:px-2.5",
        lg: "h-10 rounded-[var(--radius-md)] px-6 text-[length:var(--text-body)] has-[>svg]:px-4",
        icon: "size-9 rounded-[var(--radius-sm)]",
        "icon-xs": "size-6 rounded-[var(--radius-xs)] [&_svg:not([class*='size-'])]:size-3",
        "icon-sm": "size-8 rounded-[var(--radius-sm)]",
        "icon-lg": "size-10 rounded-[var(--radius-md)]",
      },
    },
    defaultVariants: {
      variant: "default",
      size: "default",
    },
  }
)

export type ButtonProps = React.ComponentProps<"button"> &
  VariantProps<typeof buttonVariants> & {
    asChild?: boolean
  }

function Button({
  className,
  variant = "default",
  size = "default",
  asChild = false,
  ...props
}: ButtonProps) {
  const Comp = asChild ? Slot.Root : "button"

  return (
    <Comp
      data-slot="button"
      data-variant={variant}
      data-size={size}
      className={cn(buttonVariants({ variant, size, className }))}
      {...props}
    />
  )
}

export { Button, buttonVariants }
