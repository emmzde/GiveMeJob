import { useEffect } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import type { AppScreen } from "@/app/store/appUiStore";
import { isEditableTarget, shortcutKey } from "@/lib/keyboard";

const screenByDigit: Readonly<Record<string, AppScreen>> = {
  "1": "search",
  "2": "foryou",
  "3": "inbox",
  "4": "board",
  "5": "calendar",
  "6": "insights",
  "7": "profile",
  "8": "studio",
};

export function useGlobalShortcuts(): void {
  useEffect(() => {
    function onKey(event: KeyboardEvent): void {
      const store = useAppUiStore.getState();
      if (
        event.defaultPrevented ||
        event.isComposing ||
        (document.querySelector('[aria-modal="true"]') && !store.commandPaletteOpen)
      )
        return;
      const key = shortcutKey(event);
      if (event.ctrlKey && !event.altKey && !event.metaKey) {
        if (key === "k") {
          event.preventDefault();
          store.setCommandPaletteOpen(!store.commandPaletteOpen);
          return;
        }
        if (store.commandPaletteOpen) return;
        if (key === "e") {
          event.preventDefault();
          store.toggleEmmy();
          return;
        }
        if (key === ",") {
          event.preventDefault();
          store.setScreen("settings");
          return;
        }
        const screen = screenByDigit[event.key];
        if (screen) {
          event.preventDefault();
          store.setScreen(screen);
        }
        return;
      }
      if (event.altKey || event.metaKey || isEditableTarget(event.target)) return;
      if (key === "?" && !store.commandPaletteOpen) {
        event.preventDefault();
        store.setShortcutsOpen(true);
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}
