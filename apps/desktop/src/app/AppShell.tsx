import { lazy, Suspense, useLayoutEffect, useRef } from "react";
import type { ReactNode } from "react";

import { DesktopTitlebar } from "@/app/DesktopTitlebar";
import { NavigationSidebar } from "@/app/NavigationSidebar";
import { ShortcutsDialog } from "@/app/ShortcutsDialog";
import { useAppUiStore } from "@/app/store/appUiStore";
import { useDocumentTheme } from "@/app/theme";
import { useGlobalShortcuts } from "@/app/useGlobalShortcuts";
import { Toasts } from "@/components/ui/toasts";
import { useMotionPresence } from "@/components/ui/useMotionPresence";
import type { CatalogViewState } from "@/features/catalog/catalogStatus";
import { CommandPalette } from "@/features/commands/CommandPalette";
import { useSystemEvents } from "@/features/sync/hooks";

const EmmyPanel = lazy(() => import("@/features/emmy/EmmyPanel").then((module) => ({ default: module.EmmyPanel })));
const CompareDialog = lazy(() =>
  import("@/features/compare/CompareDialog").then((module) => ({ default: module.CompareDialog })),
);

export function AppShell({ catalog, children }: { catalog: CatalogViewState; children: ReactNode }) {
  const theme = useAppUiStore((state) => state.theme);
  const emmyOpen = useAppUiStore((state) => state.emmyOpen);
  const expanded = useAppUiStore((state) => state.emmyOpen && state.emmyExpanded);
  const emmyLayer = useMotionPresence(emmyOpen ? (expanded ? "full" : "dock") : null, 210);
  const setEmmyOpen = useAppUiStore((state) => state.setEmmyOpen);
  const compareOpen = useAppUiStore((state) => state.compareOpen);
  const collapsed = useAppUiStore((state) => state.sidebarCollapsed);
  const commandTriggerRef = useRef<HTMLButtonElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const wasCollapsed = useRef(collapsed);

  useLayoutEffect(() => {
    if (wasCollapsed.current === collapsed) return;
    wasCollapsed.current = collapsed;
    const content = contentRef.current;
    if (!content?.animate || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    // The actual column width snaps once. Interpolate only the painted surface,
    // so virtual rows and container queries aren't recomputed at every frame.
    const animation = content.animate(
      [
        { transform: `translate3d(${collapsed ? 46 : -32}px,0,0)`, opacity: 0.63 },
        { transform: "translate3d(0,0,0)", opacity: 1 },
      ],
      { duration: 315, easing: "cubic-bezier(.17,.84,.24,1)" },
    );
    return () => animation.cancel();
  }, [collapsed]);
  useDocumentTheme(theme);
  useGlobalShortcuts();
  useSystemEvents();

  return (
    <main className="shell" data-collapsed={collapsed}>
      <DesktopTitlebar catalog={catalog} commandTriggerRef={commandTriggerRef} />
      <div className="shell-body">
        <NavigationSidebar />
        <div className="shell-content" hidden={expanded} ref={contentRef}>
          {children}
        </div>
        {emmyLayer ? (
          <div
            className="emmy-dock"
            data-expanded={emmyLayer === "full"}
            data-exiting={!emmyOpen}
            inert={!emmyOpen}
            aria-hidden={!emmyOpen || undefined}
          >
            <Suspense fallback={<div className="skeleton m-4 h-24" />}>
              <EmmyPanel onClose={() => setEmmyOpen(false)} />
            </Suspense>
          </div>
        ) : null}
      </div>
      <CommandPalette />
      <ShortcutsDialog />
      {compareOpen ? (
        <Suspense fallback={null}>
          <CompareDialog />
        </Suspense>
      ) : null}
      <Toasts />
    </main>
  );
}
