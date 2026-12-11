import { useQuery } from "@tanstack/react-query";
import { Minus, RefreshCw, Search, Square, X } from "lucide-react";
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
      <span className="sync-pill" role="status">
        <span className="spinner" aria-hidden="true" />
        {t("catalogPreparing")}
      </span>
    );
  }
  if (isCatalogError(catalog)) {
    return (
      <button className="sync-pill" onClick={() => openSettings("data")} type="button">
        <span className="dot dot-bad" aria-hidden="true" />
        {t("catalogError")}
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
      className="sync-pill"
      disabled={startSync.isPending}
      onClick={() => startSync.mutate()}
      title={t("syncNowHint")}
      type="button"
    >
      <span className={`dot ${data.error || data.lastRun?.status === "failed" ? "dot-warn" : data.lastSuccessAt ? "dot-good" : ""}`} aria-hidden="true" />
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
  const toggleEmmy = useAppUiStore((state) => state.toggleEmmy);
  const update = useQuery({ queryKey: systemKeys.update, queryFn: systemApi.lastUpdateInfo, staleTime: 60_000 });
  const openSettings = useAppUiStore((state) => state.openSettings);

  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="titlebar-brand" data-tauri-drag-region>
        <img alt="" src="/brand/mark-56.png" />
        <span data-tauri-drag-region>GiveMeJob!</span>
        {update.data?.available ? (
          <button className="badge badge-accent ml-1" onClick={() => openSettings("updates")} type="button">
            {tf("updateBadge", { version: update.data.latestVersion ?? "" })}
          </button>
        ) : null}
      </div>
      <button
        aria-keyshortcuts="Control+K"
        className="titlebar-command"
        onClick={() => setCommandPaletteOpen(true)}
        ref={commandTriggerRef}
        type="button"
      >
        <Search aria-hidden="true" />
        <span>{t("commandTrigger")}</span>
        <Kbd>Ctrl K</Kbd>
      </button>
      <div className="titlebar-end" data-tauri-drag-region>
        <SyncIndicator catalog={catalog} />
        <button
          aria-keyshortcuts="Control+E"
          aria-pressed={emmyOpen}
          className="sync-pill"
          onClick={toggleEmmy}
          title={emmyOpen ? t("closeEmmy") : t("openEmmy")}
          type="button"
        >
          <EmmyAvatar className="size-5" state={emmyOpen ? "listening" : "idle"} />
          <span>Emmy</span>
        </button>
        {isDesktop() ? (
          <div className="window-controls">
            <button aria-label={t("windowMinimize")} className="window-button" onClick={() => void desktopWindow.minimize()} type="button">
              <Minus aria-hidden="true" />
            </button>
            <button aria-label={t("windowMaximize")} className="window-button" onClick={() => void desktopWindow.toggleMaximize()} type="button">
              <Square aria-hidden="true" className="size-3" />
            </button>
            <button aria-label={t("windowClose")} className="window-button window-button-close" onClick={() => void desktopWindow.close()} type="button">
              <X aria-hidden="true" />
            </button>
          </div>
        ) : (
          <span className="w-3" />
        )}
      </div>
    </header>
  );
}
