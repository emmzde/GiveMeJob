import { Slot } from "@radix-ui/react-slot";
import { forwardRef } from "react";
import type { ButtonHTMLAttributes } from "react";

import { cn } from "@/lib/utils";

type ButtonVariant = "default" | "primary" | "ghost" | "danger" | "emmy";
type ButtonSize = "sm" | "md" | "lg";

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  asChild?: boolean;
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: boolean;
};

const variantClass: Record<ButtonVariant, string | undefined> = {
  default: undefined,
  primary: "btn-primary",
  ghost: "btn-ghost",
  danger: "btn-danger",
  emmy: "btn-emmy",
};

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  { asChild = false, className, variant = "default", size = "md", icon = false, type, ...props },
  ref,
) {
  const Component = asChild ? Slot : "button";
  return (
    <Component
      className={cn("btn", variantClass[variant], size === "sm" && "btn-sm", size === "lg" && "btn-lg", icon && "btn-icon", className)}
      ref={ref}
      type={asChild ? undefined : (type ?? "button")}
      {...props}
    />
  );
});
