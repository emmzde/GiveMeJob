import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ReactNode, RefObject } from "react";
import { createPortal } from "react-dom";

import { cn } from "@/lib/utils";

interface PopoverProps {
  anchorRef: RefObject<HTMLElement | null>;
  open: boolean;
  onClose(): void;
  children: ReactNode;
  align?: "start" | "end";
  className?: string;
  role?: string;
  label?: string;
  width?: number;
}

/** Lightweight anchored popover rendered in a portal. */
export function Popover({ anchorRef, open, onClose, children, align = "start", className, role = "dialog", label, width }: PopoverProps) {
  const panelRef = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState<{ top: number; left: number } | null>(null);

  const place = useCallback(() => {
    const anchor = anchorRef.current?.getBoundingClientRect();
    if (!anchor) return;
    const panelWidth = panelRef.current?.offsetWidth ?? width ?? 240;
    const panelHeight = panelRef.current?.offsetHeight ?? 200;
    let left = align === "end" ? anchor.right - panelWidth : anchor.left;
    left = Math.max(8, Math.min(left, window.innerWidth - panelWidth - 8));
    let top = anchor.bottom + 4;
    if (top + panelHeight > window.innerHeight - 8 && anchor.top - panelHeight - 4 > 8) top = anchor.top - panelHeight - 4;
    setPosition({ top, left });
  }, [align, anchorRef, width]);

  useLayoutEffect(() => {
    if (!open) return;
    place();
  }, [open, place]);

  useEffect(() => {
    if (!open) return;
    function onPointer(event: MouseEvent): void {
      const target = event.target as Node;
      if (panelRef.current?.contains(target) || anchorRef.current?.contains(target)) return;
      onClose();
    }
    function onKey(event: KeyboardEvent): void {
      if (event.key === "Escape") {
        event.stopPropagation();
        onClose();
        anchorRef.current?.focus();
      }
    }
    window.addEventListener("mousedown", onPointer);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("resize", place);
    return () => {
      window.removeEventListener("mousedown", onPointer);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("resize", place);
    };
  }, [anchorRef, onClose, open, place]);

  if (!open) return null;
  return createPortal(
    <div
      aria-label={label}
      className={cn("popover", className)}
      ref={panelRef}
      role={role}
      style={{ top: position?.top ?? -9999, left: position?.left ?? -9999, width, position: "fixed" }}
    >
      {children}
    </div>,
    document.body,
  );
}

export interface MenuItem {
  id: string;
  label: string;
  icon?: ReactNode;
  meta?: string;
  danger?: boolean;
  disabled?: boolean;
  onSelect(): void;
}

/** Menu with arrow-key navigation built on Popover. */
export function Menu({
  anchorRef,
  open,
  onClose,
  items,
  label,
  align,
}: {
  anchorRef: RefObject<HTMLElement | null>;
  open: boolean;
  onClose(): void;
  items: readonly (MenuItem | "separator")[];
  label: string;
  align?: "start" | "end";
}) {
  const listRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const frame = requestAnimationFrame(() => listRef.current?.querySelector<HTMLButtonElement>("button:not([disabled])")?.focus());
    return () => cancelAnimationFrame(frame);
  }, [open]);

  function onKeyDown(event: React.KeyboardEvent<HTMLDivElement>): void {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const buttons = [...(listRef.current?.querySelectorAll<HTMLButtonElement>("button:not([disabled])") ?? [])];
    const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const next = buttons[(index + (event.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length];
    next?.focus();
  }

  return (
    <Popover align={align} anchorRef={anchorRef} label={label} onClose={onClose} open={open} role="presentation">
      <div aria-label={label} onKeyDown={onKeyDown} ref={listRef} role="menu">
        {items.map((item, index) =>
          item === "separator" ? (
            <div className="menu-sep" key={`sep-${index}`} role="separator" />
          ) : (
            <button
              className={cn("menu-item", item.danger && "text-[var(--bad)]")}
              disabled={item.disabled}
              key={item.id}
              onClick={() => {
                onClose();
                item.onSelect();
              }}
              role="menuitem"
              type="button"
            >
              {item.icon}
              <span>{item.label}</span>
              {item.meta ? <span className="meta">{item.meta}</span> : null}
            </button>
          ),
        )}
      </div>
    </Popover>
  );
}
