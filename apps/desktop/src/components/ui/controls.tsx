import { useLayoutEffect, useRef, type ReactNode } from "react";

import { cn } from "@/lib/utils";

export function Switch({
  checked,
  onChange,
  label,
  disabled,
  id,
}: {
  checked: boolean;
  onChange(checked: boolean): void;
  label: string;
  disabled?: boolean;
  id?: string;
}) {
  return (
    <button
      aria-checked={checked}
      aria-label={label}
      className="switch"
      disabled={disabled}
      id={id}
      onClick={() => onChange(!checked)}
      role="switch"
      type="button"
    />
  );
}

// Markers follow the natural label widths. On a rapid reversal the outgoing
// marker's current box, not its resting box, becomes the next starting point.
function useSelectionMotion(value: string) {
  const rail = useRef<HTMLDivElement>(null);
  const last = useRef<HTMLElement | null>(null);
  const motion = useRef<Animation | null>(null);

  useLayoutEffect(() => {
    const next = rail.current?.querySelector<HTMLElement>(
      ":scope > :is([aria-pressed=true], [aria-selected=true]) > .selection-marker",
    ) ?? null;
    const previous = last.current;
    last.current = next;
    if (previous === next) return;
    if (
      !previous?.isConnected || !next || typeof next.animate !== "function" ||
      window.matchMedia?.("(prefers-reduced-motion: reduce)").matches
    ) {
      motion.current?.cancel();
      return;
    }
    const start = previous.getBoundingClientRect();
    const end = next.getBoundingClientRect();
    motion.current?.cancel();
    if (!start.width || !end.width) return;
    const dx = start.left - end.left;
    const ratio = start.width / end.width;
    motion.current = next.animate(
      [{ transform: `translateX(${dx}px) scaleX(${ratio})` }, { transform: "translateX(0) scaleX(1)" }],
      { duration: 295, easing: "cubic-bezier(.2,.85,.25,1)" },
    );
  }, [value]);

  useLayoutEffect(() => () => motion.current?.cancel(), []);
  return rail;
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
  className,
}: {
  value: T;
  options: readonly { value: T; label: string }[];
  onChange(value: T): void;
  label: string;
  className?: string;
}) {
  const rail = useSelectionMotion(value);
  return (
    <div ref={rail} aria-label={label} className={cn("segmented selection-rail", className)} role="group">
      {options.map((option) => (
        <button
          aria-pressed={option.value === value}
          key={option.value}
          onClick={() => onChange(option.value)}
          type="button"
        >
          <span aria-hidden className="selection-marker" />
          {option.label}
        </button>
      ))}
    </div>
  );
}

export function EmptyState({
  icon,
  title,
  children,
  actions,
  className,
}: {
  icon?: ReactNode;
  title: string;
  children?: ReactNode;
  actions?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn("empty", className)}>
      {icon ? <span className="empty-icon">{icon}</span> : null}
      <h2>{title}</h2>
      {children ? <p>{children}</p> : null}
      {actions ? <div className="actions">{actions}</div> : null}
    </div>
  );
}

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="kbd">{children}</kbd>;
}

export function Progress({ value, label }: { value: number | null; label: string }) {
  const percent = value === null ? null : Math.max(0, Math.min(100, value));
  return (
    <div
      aria-label={label}
      aria-valuemax={100}
      aria-valuemin={0}
      aria-valuenow={percent ?? undefined}
      className="progress"
      data-indeterminate={value === null}
      role="progressbar"
    >
      <span style={{ transform: percent === null ? undefined : `scaleX(${percent / 100})` }} />
    </div>
  );
}

export function Skeleton({ className, style }: { className?: string; style?: React.CSSProperties }) {
  return <span aria-hidden="true" className={cn("skeleton block", className)} style={style} />;
}

export function Tabs<T extends string>({
  value,
  options,
  onChange,
  label,
}: {
  value: T;
  options: readonly { value: T; label: string; count?: number }[];
  onChange(value: T): void;
  label: string;
}) {
  const rail = useSelectionMotion(value);
  return (
    <div ref={rail} aria-label={label} className="tabs selection-rail" role="tablist">
      {options.map((option) => (
        <button
          aria-selected={option.value === value}
          className="tab"
          key={option.value}
          onClick={() => onChange(option.value)}
          tabIndex={option.value === value ? 0 : -1}
          onKeyDown={(event) => {
            const index = options.indexOf(option);
            const destination = {
              ArrowRight: (index + 1) % options.length,
              ArrowLeft: (index + options.length - 1) % options.length,
              Home: 0,
              End: options.length - 1,
            }[event.key];
            if (destination === undefined) return;
            event.preventDefault();
            const next = options[destination];
            if (!next) return;
            const tabs = event.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>('[role="tab"]');
            tabs?.[destination]?.focus();
            onChange(next.value);
          }}
          role="tab"
          type="button"
        >
          <span aria-hidden className="selection-marker" />
          {option.label}
          {option.count !== undefined ? (
            <span className="ml-1.5 text-[var(--text-tertiary)] tabular">{option.count}</span>
          ) : null}
        </button>
      ))}
    </div>
  );
}
