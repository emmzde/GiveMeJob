import { useEffect, useState } from "react";

/** Keep only the exiting visual mounted. Callers make that layer inert and
 * detach their keyboard/focus handling as soon as the open state changes. */
export function useMotionPresence<T extends string>(state: T | null, duration = 180): T | null {
  const [last, setLast] = useState(state);
  if (state !== null && last !== state) setLast(state);

  useEffect(() => {
    if (state || !last) return;
    const timer = window.setTimeout(() => setLast(null), duration);
    return () => window.clearTimeout(timer);
  }, [duration, last, state]);

  if (state || !last) return state;
  if (typeof Element.prototype.animate !== "function" || window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
    return null;
  }
  return last;
}
