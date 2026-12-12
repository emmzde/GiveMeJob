import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";

import { toast } from "@/app/store/toastStore";
import { sourceText } from "@/features/settings/sourcePresentation";
import { jobText } from "@/features/sync/presentation";
import { plural } from "@/lib/format";
import { t, tf } from "@/lib/i18n";
import { systemApi, systemKeys } from "@/lib/system";
import type { AppSettings, SyncStatus } from "@/lib/system";
import { workspaceKeys } from "@/lib/workspace";

export function useSyncStatus() {
  return useQuery({
    queryKey: systemKeys.syncStatus,
    queryFn: systemApi.syncStatus,
    staleTime: 15_000,
    // Local status only: keep relative times current, never poll the jobs API here.
    refetchInterval: 60_000,
  });
}

export function useAppSettings() {
  return useQuery({ queryKey: systemKeys.settings, queryFn: systemApi.settings });
}

export function useSaveSettings() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: systemApi.saveSettings,
    onSuccess: (settings: AppSettings) => {
      queryClient.setQueryData(systemKeys.settings, settings);
      void queryClient.invalidateQueries({ queryKey: systemKeys.syncStatus });
    },
    onError: () => toast(t("settingsSaveFailed"), { tone: "bad" }),
  });
}

export function useStartSync() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (sourceId: string | void) =>
      sourceId === undefined ? systemApi.syncStart() : systemApi.syncSource(sourceId),
    onSuccess: (status) => queryClient.setQueryData(systemKeys.syncStatus, status),
    onError: () => toast(t("syncStartFailed"), { tone: "bad" }),
  });
}

export function syncSummary(status: SyncStatus): { title: string; detail?: string; tone: "good" | "bad" | "neutral" } {
  if (status.error === "sources_cooldown") return { title: sourceText("cooldown"), tone: "neutral" };
  if (status.error === "jobicy_cooldown") return { title: jobText("cooldown"), tone: "neutral" };
  if (status.error === "sync_no_sources") return { title: jobText("noSources"), tone: "neutral" };
  if (status.error === "alerts_failed") return { title: jobText("failedAlerts"), tone: "bad" };
  if (status.error) return { title: t("syncFailed"), detail: t("syncFailedHint"), tone: "bad" };
  const run = status.lastRun;
  if (!run) return { title: t("syncNever"), tone: "neutral" };
  if (run.status === "failed") return { title: t("syncFailed"), detail: t("syncFailedHint"), tone: "bad" };
  if (run.status === "cancelled") return { title: t("syncCancelled"), tone: "neutral" };
  const detail = tf("syncResultDetail", {
    added: run.added,
    closed: run.closed,
    addedWord: plural(run.added, { one: t("vacancyOne"), few: t("vacancyFew"), many: t("vacancyMany") }),
  });
  return {
    title: run.status === "partial" ? t("syncPartial") : t("syncFinished"),
    detail: run.sourcesFailed > 0 ? `${detail} ${tf("syncSourcesFailed", { count: run.sourcesFailed })}` : detail,
    tone: run.status === "partial" ? "neutral" : "good",
  };
}

/** Keeps caches in step with background work done by the desktop core. */
export function useSystemEvents(): void {
  const queryClient = useQueryClient();
  useEffect(() => {
    const unlisteners: Array<() => void> = [];
    let active = true;
    const keep = (promise: Promise<() => void>) =>
      void promise
        .then((unlisten) => (active ? unlisteners.push(unlisten) : unlisten()))
        .catch(() => undefined);

    keep(
      systemApi.onSyncProgress((progress) => {
        queryClient.setQueryData<SyncStatus>(systemKeys.syncStatus, (current) =>
          current ? { ...current, running: true, progress } : current,
        );
      }),
    );
    keep(
      systemApi.onSyncFinished((status) => {
        queryClient.setQueryData(systemKeys.syncStatus, status);
        // A failed run can change a source's error and cooldown without adding a job.
        void queryClient.invalidateQueries({ queryKey: systemKeys.sources }, { cancelRefetch: false });
        const summary = syncSummary(status);
        if (status.error || status.lastRun?.trigger === "manual" || summary.tone === "bad") {
          toast(summary.title, { tone: summary.tone, detail: summary.detail });
        }
      }),
    );
    keep(
      systemApi.onLibraryChanged(() => {
        void queryClient.invalidateQueries({ queryKey: ["catalog"] });
        void queryClient.invalidateQueries({ queryKey: ["career"] });
        void queryClient.invalidateQueries({ queryKey: systemKeys.sources }, { cancelRefetch: false });
        void queryClient.invalidateQueries({ queryKey: systemKeys.syncStatus });
        void queryClient.invalidateQueries({ queryKey: workspaceKeys.alertLists });
        // Even a zero-match sync advances lastCheckedAt. Reuse a refresh
        // started by alerts://changed if both events arrive together.
        void queryClient.invalidateQueries({ queryKey: workspaceKeys.savedSearches }, { cancelRefetch: false });
      }),
    );
    keep(
      systemApi.onAlertsChanged((unread) => {
        queryClient.setQueryData(workspaceKeys.unread, unread);
        void queryClient.invalidateQueries({ queryKey: workspaceKeys.savedSearches });
        void queryClient.invalidateQueries({ queryKey: workspaceKeys.alertLists });
      }),
    );
    keep(
      systemApi.onReminderDue(() => {
        void queryClient.invalidateQueries({ queryKey: workspaceKeys.reminders });
        void queryClient.invalidateQueries({ queryKey: workspaceKeys.applications });
      }),
    );
    keep(
      systemApi.onUpdateAvailable((info) => {
        queryClient.setQueryData(systemKeys.update, info);
      }),
    );
    return () => {
      active = false;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, [queryClient]);
}
