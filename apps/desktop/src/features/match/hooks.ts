import { useQueries, useQuery } from "@tanstack/react-query";

import { SEARCH_PAGE_SIZE, type JobId } from "@/lib/catalog";
import { getMatchBreakdown, getMatchBreakdowns } from "@/lib/match";
import type { JobMatch, MatchBreakdown } from "@/lib/match";
import { getProfile, profileQueryKey } from "@/lib/profile";

const MATCH_BATCH_SIZE = 200;

export async function loadMatchBatches(jobIds: readonly JobId[]): Promise<JobMatch[]> {
  const matches: JobMatch[] = [];
  for (let index = 0; index < jobIds.length; index += MATCH_BATCH_SIZE) {
    const batch = jobIds.slice(index, index + MATCH_BATCH_SIZE);
    matches.push(...(await getMatchBreakdowns(batch)));
  }
  return matches;
}

// Stable windows let the list reuse scores when the next result page arrives.
// Include the virtualizer's overscan to start fetching before a row is visible.
export function matchWindows(ids: readonly JobId[], start: number, end: number) {
  const windows: JobId[][] = [];
  const size = SEARCH_PAGE_SIZE;
  for (let i = Math.floor(start / size) * size; i <= end && i < ids.length; i += size) {
    windows.push(ids.slice(i, i + size));
  }
  return windows;
}

export function useJobMatches(jobIds: readonly JobId[], start: number, end: number) {
  const profile = useQuery({
    queryFn: getProfile,
    queryKey: profileQueryKey,
    retry: false,
  });
  const hasProfile = profile.data != null;
  const batches = useQueries({
    queries: (hasProfile ? matchWindows(jobIds, start, end) : []).map((ids) => ({
      queryFn: () => loadMatchBatches(ids),
      queryKey: ["catalog", "matches", profile.data?.version, ids],
      retry: false,
      staleTime: Number.POSITIVE_INFINITY,
    })),
  });
  const byJobId = new Map<JobId, MatchBreakdown | null>();
  for (const batch of batches) {
    for (const match of batch.data ?? []) byJobId.set(match.jobId, match.breakdown);
  }
  return { byJobId, hasProfile, isPending: batches.some((batch) => batch.isPending) };
}

export function useJobMatch(jobId: JobId | null) {
  const profile = useQuery({
    queryFn: getProfile,
    queryKey: profileQueryKey,
    retry: false,
  });
  const match = useQuery<MatchBreakdown | null>({
    enabled: jobId !== null && profile.data !== null && profile.data !== undefined,
    queryFn: () => (jobId === null ? Promise.resolve(null) : getMatchBreakdown(jobId)),
    queryKey: ["catalog", "match", profile.data?.version ?? null, jobId],
    retry: false,
    staleTime: Number.POSITIVE_INFINITY,
  });
  return {
    ...match,
    isError: profile.isError || match.isError,
    isPending: profile.isPending || (profile.data != null && match.isPending),
    hasProfile: profile.data !== null && profile.data !== undefined,
  };
}
