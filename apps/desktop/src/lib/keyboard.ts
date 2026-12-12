export function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const editableAncestor = target.closest<HTMLElement>("[contenteditable]");
  return (
    target.matches("input, textarea, select") ||
    target.isContentEditable ||
    (editableAncestor !== null && editableAncestor.contentEditable !== "false")
  );
}

// Letter shortcuts should work with the Russian keyboard layout as well.
export function shortcutKey(event: KeyboardEvent): string {
  if (/^Key[A-Z]$/.test(event.code)) return event.code.slice(3).toLowerCase();
  if (event.code === "Comma") return ",";
  if (event.code === "Slash") return event.shiftKey ? "?" : "/";
  return event.key.toLowerCase();
}
