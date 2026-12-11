import { lazy, Suspense, useRef } from "react";
import type { ReactNode } from "react";

import { DesktopTitlebar } from "@/app/DesktopTitlebar";
import { NavigationSidebar } from "@/app/NavigationSidebar";
import { ShortcutsDialog } from "@/app/ShortcutsDialog";
import { useAppUiStore } from "@/app/store/appUiStore";
import { useDocumentTheme } from "@/app/theme";
import { useGlobalShortcuts } from "@/app/useGlobalShortcuts";
import { Toasts } from "@/components/ui/toasts";
import type { CatalogViewState } from "@/features/catalog/catalogStatus";
import { CommandPalette } from "@/features/commands/CommandPalette";
import { useSystemEvents } from "@/features/sync/hooks";
import { t } from "@/lib/i18n";

const EmmyPanel = lazy(() => import("@/features/emmy/EmmyPanel").then((module) => ({ default: module.EmmyPanel })));
const CompareDialog = lazy(() =>
  import("@/features/compare/CompareDialog").then((module) => ({ default: module.CompareDialog })),
);

export function AppShell({ catalog, children }: { catalog: CatalogViewState; children: ReactNode }) {
  const theme = useAppUiStore((state) => state.theme);
  const emmyOpen = useAppUiStore((state) => state.emmyOpen);
  const setEmmyOpen = useAppUiStore((state) => state.setEmmyOpen);
  const compareOpen = useAppUiStore((state) => state.compareOpen);
  const commandTriggerRef = useRef<HTMLButtonElement>(null);
  useDocumentTheme(theme);
  useGlobalShortcuts();
  useSystemEvents();

  return (
    <main className="shell">
      <DesktopTitlebar catalog={catalog} commandTriggerRef={commandTriggerRef} />
      <div className="shell-body">
        <NavigationSidebar />
        <div className="shell-content">{children}</div>
        {emmyOpen ? (
          <aside aria-label={t("emmyPanelLabel")} className="emmy-dock">
            <Suspense fallback={<div className="skeleton m-4 h-24" />}>
              <EmmyPanel onClose={() => setEmmyOpen(false)} />
            </Suspense>
          </aside>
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
