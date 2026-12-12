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
export function Popover({
  anchorRef,
  open,
  onClose,
  children,
  align = "start",
  className,
  role = "dialog",
  label,
  width,
}: PopoverProps) {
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
    if (top + panelHeight > window.innerHeight - 8 && anchor.top - panelHeight - 4 > 8)
      top = anchor.top - panelHeight - 4;
    top = Math.min(top, Math.max(8, window.innerHeight - panelHeight - 8));
    setPosition((previous) => (previous?.top === top && previous.left === left ? previous : { top, left }));
  }, [align, anchorRef, width]);

  useLayoutEffect(() => {
    if (!open) return;
    place();
    const panel = panelRef.current;
    if (!panel) return;
    if (role === "dialog") {
      panel
        .querySelector<HTMLElement>("[data-autofocus], input:not([disabled]), button:not([disabled])")
        ?.focus({ preventScroll: true });
    }
    const observer = new ResizeObserver(place);
    observer.observe(panel);
    return () => observer.disconnect();
  }, [open, place, role]);

  useEffect(() => {
    if (!open) return;
    // A pane can be hidden while this portal remains mounted (switch screen,
    // or shrink the workspace while the job inspector is open).
    function updateAnchor(): void {
      const anchor = anchorRef.current;
      if (!anchor || anchor.closest("[hidden]") || getComputedStyle(anchor).visibility === "hidden") {
        onClose();
        return;
      }
      place();
    }
    const anchorObserver = new ResizeObserver(updateAnchor);
    if (anchorRef.current) anchorObserver.observe(anchorRef.current);
    function onPointer(event: MouseEvent): void {
      const target = event.target as Node;
      if (panelRef.current?.contains(target) || anchorRef.current?.contains(target)) return;
      onClose();
    }
    function onScroll(event: Event): void {
      // Scrolling a long result list or a menu's own options does not move
      // an anchor outside that list. Avoid a forced layout on those frames.
      if (event.target instanceof Element && !event.target.contains(anchorRef.current)) return;
      place();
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
    window.addEventListener("resize", updateAnchor);
    window.addEventListener("scroll", onScroll, true);
    return () => {
      window.removeEventListener("mousedown", onPointer);
      window.removeEventListener("keydown", onKey, true);
      anchorObserver.disconnect();
      window.removeEventListener("resize", updateAnchor);
      window.removeEventListener("scroll", onScroll, true);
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
    const frame = requestAnimationFrame(() =>
      listRef.current?.querySelector<HTMLButtonElement>("button:not([disabled])")?.focus(),
    );
    return () => cancelAnimationFrame(frame);
  }, [open]);

  function onKeyDown(event: React.KeyboardEvent<HTMLDivElement>): void {
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const buttons = [...(listRef.current?.querySelectorAll<HTMLButtonElement>("button:not([disabled])") ?? [])];
    const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const next = {
      Home: 0,
      End: buttons.length - 1,
      ArrowUp: (index - 1 + buttons.length) % buttons.length,
      ArrowDown: (index + 1) % buttons.length,
    }[event.key];
    if (next !== undefined) buttons[next]?.focus();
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
