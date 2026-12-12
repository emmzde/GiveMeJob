import { useQuery } from "@tanstack/react-query";
import { Keyboard, Minus, PanelLeft, RefreshCw, Search, Square, X } from "lucide-react";
import type { RefObject } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { Kbd } from "@/components/ui/controls";
import { isCatalogError, isCatalogWorking } from "@/features/catalog/catalogStatus";
import type { CatalogViewState } from "@/features/catalog/catalogStatus";
import { EmmyAvatar } from "@/features/emmy/EmmyAvatar";
import { useStartSync, useSyncStatus } from "@/features/sync/hooks";
import { formatRelative } from "@/lib/format";
import { t, tf } from "@/lib/i18n";
import { isDesktop } from "@/lib/ipc";
import { systemApi, systemKeys } from "@/lib/system";
import { desktopWindow } from "@/lib/tauri/window";

function SyncIndicator({ catalog }: { catalog: CatalogViewState }) {
  const status = useSyncStatus();
  const startSync = useStartSync();
  const openSettings = useAppUiStore((state) => state.openSettings);
  const data = status.data;

  if (isCatalogWorking(catalog)) {
    return (
      <span className="sync-pill" role="status" title={t("catalogPreparing")}>
        <span className="spinner" aria-hidden="true" />
        <span>{t("catalogPreparing")}</span>
      </span>
    );
  }
  if (isCatalogError(catalog)) {
    return (
      <button className="sync-pill" onClick={() => openSettings("data")} title={t("catalogError")} type="button">
        <span className="dot dot-bad" aria-hidden="true" />
        <span>{t("catalogError")}</span>
      </button>
    );
  }
  if (!isDesktop() || !data) return null;
  if (data.running) {
    const progress = data.progress;
    return (
      <button className="sync-pill" onClick={() => openSettings("sources")} title={t("syncOpenSources")} type="button">
        <span className="spinner" aria-hidden="true" />
        <span className="tabular">
          {progress && progress.total > 0
            ? tf("syncingProgress", { done: progress.done, total: progress.total })
            : t("syncing")}
        </span>
      </button>
    );
  }
  const updated = formatRelative(data.lastSuccessAt);
  return (
    <button
      className="sync-pill sync-action"
      disabled={startSync.isPending}
      onClick={() => startSync.mutate()}
      aria-label={t("syncNowHint")}
      title={t("syncNowHint")}
      type="button"
    >
      <span
        className={`dot ${data.error || data.lastRun?.status === "failed" ? "dot-warn" : data.lastSuccessAt ? "dot-good" : ""}`}
        aria-hidden="true"
      />
      <span>{updated ? tf("syncUpdatedAgo", { when: updated }) : t("syncNever")}</span>
      <RefreshCw aria-hidden="true" className="size-3.5" />
    </button>
  );
}

export function DesktopTitlebar({
  catalog,
  commandTriggerRef,
}: {
  catalog: CatalogViewState;
  commandTriggerRef?: RefObject<HTMLButtonElement | null>;
}) {
  const setCommandPaletteOpen = useAppUiStore((state) => state.setCommandPaletteOpen);
  const emmyOpen = useAppUiStore((state) => state.emmyOpen);
  const sidebarCollapsed = useAppUiStore((s) => s.sidebarCollapsed);
  const toggleSidebar = useAppUiStore((s) => s.toggleSidebar);
  const setShortcutsOpen = useAppUiStore((s) => s.setShortcutsOpen);
  const toggleEmmy = useAppUiStore((state) => state.toggleEmmy);
  const update = useQuery({ queryKey: systemKeys.update, queryFn: systemApi.lastUpdateInfo, staleTime: 60_000 });
  const openSettings = useAppUiStore((state) => state.openSettings);

  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="titlebar-brand" data-tauri-drag-region>
        <img alt="" src="/brand/mark-56.png" />
        <span data-tauri-drag-region>GiveMeJob!</span>
        <button
          className="btn btn-ghost btn-icon toggle-nav"
          aria-controls="workspace-navigation"
          aria-expanded={!sidebarCollapsed}
          aria-label={t(sidebarCollapsed ? "expandNav" : "collapseNav")}
          title={t(sidebarCollapsed ? "expandNav" : "collapseNav")}
          type="button"
          onClick={toggleSidebar}
        >
          <PanelLeft aria-hidden="true" />
        </button>
      </div>
      <button
        aria-keyshortcuts="Control+K"
        aria-label={t("commandTrigger")}
        aria-haspopup="dialog"
        className="titlebar-command"
        onClick={() => setCommandPaletteOpen(true)}
        ref={commandTriggerRef}
        type="button"
      >
        <Search aria-hidden="true" />
        <span>{t("commandTrigger")}</span>
        <span className="command-keys" aria-hidden="true">
          <Kbd>Ctrl</Kbd>
          <Kbd>K</Kbd>
        </span>
      </button>
      <div className="titlebar-end" data-tauri-drag-region>
        {update.data?.available && (
          <button className="badge badge-accent" onClick={() => openSettings("updates")} type="button">
            {tf("updateBadge", { version: update.data.latestVersion ?? "" })}
          </button>
        )}
        <SyncIndicator catalog={catalog} />
        <button
          className="btn btn-ghost btn-icon shortcuts-trigger"
          aria-haspopup="dialog"
          aria-label={t("keyboardShortcuts")}
          title={t("keyboardShortcuts") + " (?)"}
          onClick={() => setShortcutsOpen(true)}
          type="button"
        >
          <Keyboard aria-hidden="true" />
        </button>
        <button
          aria-keyshortcuts="Control+E"
          aria-pressed={emmyOpen}
          className="sync-pill assistant-trigger"
          aria-label={t(emmyOpen ? "closeEmmy" : "openEmmy")}
          onClick={toggleEmmy}
          title={emmyOpen ? t("closeEmmy") : t("openEmmy")}
          type="button"
        >
          <EmmyAvatar className="size-5" state={emmyOpen ? "listening" : "idle"} />
          <span>Emmy AI</span>
        </button>
        {isDesktop() ? (
          <div className="window-controls">
            <button
              aria-label={t("windowMinimize")}
              className="window-button"
              onClick={() => void desktopWindow.minimize()}
              type="button"
            >
              <Minus aria-hidden="true" />
            </button>
            <button
              aria-label={t("windowMaximize")}
              className="window-button"
              onClick={() => void desktopWindow.toggleMaximize()}
              type="button"
            >
              <Square aria-hidden="true" className="size-3" />
            </button>
            <button
              aria-label={t("windowClose")}
              className="window-button window-button-close"
              onClick={() => void desktopWindow.close()}
              type="button"
            >
              <X aria-hidden="true" />
            </button>
          </div>
        ) : null}
      </div>
    </header>
  );
}
