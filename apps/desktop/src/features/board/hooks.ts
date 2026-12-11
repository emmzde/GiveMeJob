import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { toast } from "@/app/store/toastStore";
import type { JobId } from "@/lib/catalog";
import { t } from "@/lib/i18n";
import { workspaceApi, workspaceKeys } from "@/lib/workspace";
import type { Application, ApplicationPatch, Stage } from "@/lib/workspace";

export function useApplications() {
  return useQuery({ queryKey: workspaceKeys.applications, queryFn: () => workspaceApi.listApplications(true) });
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
    mutationFn: ({ id, patch }: { id: string; patch: ApplicationPatch }) => workspaceApi.updateApplication(id, patch),
    onMutate: async ({ id, patch }) => {
      await queryClient.cancelQueries({ queryKey: workspaceKeys.applications });
      const previous = queryClient.getQueryData<Application[]>(workspaceKeys.applications);
      queryClient.setQueryData<Application[]>(workspaceKeys.applications, (current) =>
        current?.map((item) => (item.id === id ? { ...item, ...patch } : item)),
      );
      return { previous };
    },
    onError: (_error, _input, context) => {
      if (context?.previous) queryClient.setQueryData(workspaceKeys.applications, context.previous);
      toast(t("applicationUpdateFailed"), { tone: "bad" });
    },
    onSettled: () => invalidateWorkspace(queryClient),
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
