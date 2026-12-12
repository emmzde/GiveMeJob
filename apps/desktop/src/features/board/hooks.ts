import { useMutation, useMutationState, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback } from "react";

import { toast } from "@/app/store/toastStore";
import type { JobId } from "@/lib/catalog";
import { t } from "@/lib/i18n";
import { workspaceApi, workspaceKeys } from "@/lib/workspace";
import type { Application, ApplicationPatch, Stage } from "@/lib/workspace";

const updateKey = ["workspace", "update-application"] as const;
type ApplicationUpdate = { id: string; patch: ApplicationPatch };

export function useApplications() {
  // Project pending moves over confirmed rows. An unrelated failure or refetch
  // must never replace the entire board with an earlier optimistic snapshot.
  const pending = useMutationState({
    filters: { mutationKey: updateKey, status: "pending" },
    select: (mutation) => mutation.state.variables as ApplicationUpdate,
  });
  const select = useCallback(
    (rows: Application[]) => {
      if (!pending.length) return rows;
      return rows.map((item) =>
        pending.reduce((row, { id, patch }) => (row.id === id ? { ...row, ...patch } : row), item),
      );
    },
    [pending],
  );
  return useQuery({ queryKey: workspaceKeys.applications, queryFn: () => workspaceApi.listApplications(true), select });
}

export function useApplicationForJob(jobId: JobId | null) {
  return useQuery({
    queryKey: workspaceKeys.applicationForJob(jobId),
    queryFn: () => (jobId ? workspaceApi.applicationForJob(jobId) : Promise.resolve(null)),
    enabled: jobId !== null,
  });
}

function invalidateWorkspace(queryClient: ReturnType<typeof useQueryClient>): void {
  void queryClient.invalidateQueries({ queryKey: ["workspace"] });
  void queryClient.invalidateQueries({ queryKey: ["career", "compare"] });
  void queryClient.invalidateQueries({ queryKey: ["career", "recommendations"] });
}

export function useTrackJob() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ jobId, stage }: { jobId: JobId; stage?: Stage }) => workspaceApi.trackJob(jobId, stage),
    onSuccess: (application, { jobId }) => {
      queryClient.setQueryData(workspaceKeys.applicationForJob(jobId), application);
      invalidateWorkspace(queryClient);
    },
    onError: () => toast(t("trackFailed"), { tone: "bad" }),
  });
}

export function useUpdateApplication() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationKey: updateKey,
    scope: { id: "application-updates" },
    mutationFn: ({ id, patch }: ApplicationUpdate) => workspaceApi.updateApplication(id, patch),
    onSuccess: async (updated) => {
      await queryClient.cancelQueries({ queryKey: workspaceKeys.applications });
      queryClient.setQueryData<Application[]>(workspaceKeys.applications, (current) =>
        current?.map((item) => (item.id === updated.id ? updated : item)),
      );
    },
    onError: () => toast(t("applicationUpdateFailed"), { tone: "bad" }),
    onSettled: () => {
      // The settling mutation still counts as pending until this callback returns.
      if (queryClient.isMutating({ mutationKey: updateKey }) === 1) invalidateWorkspace(queryClient);
    },
  });
}

export function useDeleteApplication() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => workspaceApi.deleteApplication(id),
    onSuccess: () => invalidateWorkspace(queryClient),
    onError: () => toast(t("applicationUpdateFailed"), { tone: "bad" }),
  });
}
