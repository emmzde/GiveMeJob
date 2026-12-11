import { useVirtualizer } from "@tanstack/react-virtual";
import { SearchX } from "lucide-react";
import { useEffect, useMemo, useRef } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { CompanyAvatar } from "@/components/ui/company-avatar";
import { EmptyState } from "@/components/ui/controls";
import { formatSalaryRange, normalizeJobTitle } from "@/features/feed/jobPresentation";
import { remoteModeLabels } from "@/features/feed/searchLabels";
import { MatchScore } from "@/features/match/MatchScore";
import { useJobMatches } from "@/features/match/hooks";
import type { JobSummary, SearchCursor } from "@/lib/catalog";
import { daysSince, formatAge, formatDate } from "@/lib/format";
import { t } from "@/lib/i18n";
import { isEditableTarget } from "@/lib/keyboard";

interface FeedProps {
  jobs: readonly JobSummary[];
  active: boolean;
  isCatalogReady: boolean;
  isInitialLoading: boolean;
  isFetching: boolean;
  errorMessage: string | null;
  nextCursor: SearchCursor | null;
  isFetchingNextPage: boolean;
  canLoadNextPage: boolean;
  onLoadMore(): void;
  emptyActions?: React.ReactNode;
}

const ROW_HEIGHT = 55;
const VIRTUALIZATION_THRESHOLD = 60;
const LOAD_MORE_THRESHOLD = 6;

export function freshnessDot(job: Pick<JobSummary, "status" | "postedAt">): { tone: string; label: string } {
  if (job.status === "closed") return { tone: "dot-bad", label: t("statusClosed") };
  if (job.status === "stale") return { tone: "dot-warn", label: t("statusStale") };
  const age = daysSince(job.postedAt);
  if (job.status === "active" && age !== null && age <= 14) return { tone: "dot-good", label: t("statusFresh") };
  return { tone: "", label: job.status === "active" ? t("statusActive") : t("statusUnknown") };
}

function isNewJob(job: JobSummary): boolean {
  const seen = daysSince(job.firstSeenAt);
  return job.status === "active" && seen !== null && seen <= 2 && job.firstSeenAt !== undefined;
}

export function JobRow({
  job,
  selected,
  compared,
  matchProps,
  onSelect,
  tabIndex,
  index,
  total,
}: {
  job: JobSummary;
  selected: boolean;
  compared: boolean;
  matchProps: Parameters<typeof MatchScore>[0];
  onSelect(): void;
  tabIndex: number;
  index: number;
  total: number;
}) {
  const salary = formatSalaryRange(job);
  const dot = freshnessDot(job);
  const posted = formatAge(job.postedAt ?? job.firstSeenAt);
  return (
    <div aria-posinset={index + 1} aria-setsize={total} role="listitem">
      <button
        aria-current={selected ? "true" : undefined}
        className="job-row"
        data-compared={compared}
        data-job-id={job.id}
        onClick={onSelect}
        tabIndex={tabIndex}
        type="button"
      >
        <CompanyAvatar name={job.company} />
        <span className="job-row-main">
          <span className="job-row-title">{normalizeJobTitle(job.title)}</span>
          <span className="job-row-sub">
            <span>{job.company}</span>
            {job.remoteMode ? <span className="faint">{remoteModeLabels[job.remoteMode]}</span> : null}
            {isNewJob(job) ? <span className="job-new">{t("newBadge")}</span> : null}
          </span>
        </span>
        <span className="job-row-col job-row-location">{job.locationText || "—"}</span>
        <span className="job-row-col job-row-salary" data-empty={salary === null}>
          {salary ?? t("salaryNotSpecified")}
        </span>
        <MatchScore {...matchProps} />
        <span className="job-row-posted" title={`${dot.label}${job.postedAt ? ` · ${formatDate(job.postedAt)}` : ""}`}>
          <span className={`dot ${dot.tone}`} aria-hidden="true" />
          <span>{posted ?? "—"}</span>
          <span className="sr-only">{dot.label}</span>
        </span>
      </button>
    </div>
  );
}

function SkeletonRows({ count }: { count: number }) {
  return (
    <div aria-hidden="true" data-testid="feed-skeleton">
      {Array.from({ length: count }, (_, index) => (
        <div className="job-row" key={index}>
          <span className="skeleton size-7" />
          <span className="grid gap-1.5">
            <span className="skeleton h-3 w-3/5" />
            <span className="skeleton h-2.5 w-2/5" />
          </span>
        </div>
      ))}
    </div>
  );
}

export function Feed({
  jobs,
  active,
  isCatalogReady,
  isInitialLoading,
  isFetching,
  errorMessage,
  nextCursor,
  isFetchingNextPage,
  canLoadNextPage,
  onLoadMore,
  emptyActions,
}: FeedProps) {
  const selectedId = useAppUiStore((state) => state.selectedId);
  const selectJob = useAppUiStore((state) => state.selectJob);
  const compareIds = useAppUiStore((state) => state.compareIds);
  const jobIds = useMemo(() => jobs.map((job) => job.id), [jobs]);
  const matches = useJobMatches(jobIds);
  const scrollRef = useRef<HTMLDivElement>(null);
  const requestedCursor = useRef<SearchCursor | null>(null);
  const virtualize = jobs.length > VIRTUALIZATION_THRESHOLD;
  // TanStack Virtual intentionally exposes mutable measurement methods.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: jobs.length,
    enabled: virtualize,
    estimateSize: () => ROW_HEIGHT,
    getItemKey: (index) => jobs[index]?.id ?? index,
    getScrollElement: () => scrollRef.current,
    initialRect: { height: 720, width: 720 },
    overscan: 8,
  });
  const virtualRows = virtualizer.getVirtualItems();
  const lastIndex = virtualRows.at(-1)?.index;

  useEffect(() => {
    if (!virtualize || !canLoadNextPage || nextCursor === null || lastIndex === undefined) return;
    if (lastIndex < jobs.length - LOAD_MORE_THRESHOLD || requestedCursor.current === nextCursor) return;
    requestedCursor.current = nextCursor;
    onLoadMore();
  }, [canLoadNextPage, jobs.length, lastIndex, nextCursor, onLoadMore, virtualize]);

  useEffect(() => {
    if (virtualize || !canLoadNextPage || nextCursor === null) return;
    const element = scrollRef.current;
    if (!element) return;
    const scrollElement = element;
    function check(): void {
      const remaining = scrollElement.scrollHeight - scrollElement.scrollTop - scrollElement.clientHeight;
      if (remaining > ROW_HEIGHT * LOAD_MORE_THRESHOLD || requestedCursor.current === nextCursor) return;
      requestedCursor.current = nextCursor;
      onLoadMore();
    }
    check();
    scrollElement.addEventListener("scroll", check, { passive: true });
    return () => scrollElement.removeEventListener("scroll", check);
  }, [canLoadNextPage, nextCursor, onLoadMore, virtualize]);

  useEffect(() => {
    if (!active) return;
    function onKey(event: KeyboardEvent): void {
      if (event.ctrlKey || event.altKey || event.metaKey || isEditableTarget(event.target)) return;
      if (document.querySelector('[role="dialog"][aria-modal="true"]')) return;
      const isArrow = event.key === "ArrowDown" || event.key === "ArrowUp";
      if (isArrow && !scrollRef.current?.contains(document.activeElement)) return;
      const delta = event.key === "j" || event.key === "ArrowDown" ? 1 : event.key === "k" || event.key === "ArrowUp" ? -1 : 0;
      if (delta === 0 || jobs.length === 0) return;
      event.preventDefault();
      const current = jobs.findIndex((job) => job.id === selectedId);
      const nextIndex = Math.max(0, Math.min(jobs.length - 1, current + delta));
      const next = jobs[nextIndex];
      if (!next) return;
      selectJob(next.id);
      if (virtualize) virtualizer.scrollToIndex(nextIndex, { align: "auto" });
      requestAnimationFrame(() => {
        const row = scrollRef.current?.querySelector<HTMLButtonElement>(`[data-job-id="${next.id}"]`);
        if (!virtualize) row?.scrollIntoView?.({ block: "nearest" });
        row?.focus();
      });
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, jobs, selectJob, selectedId, virtualize, virtualizer]);

  function row(job: JobSummary, index: number) {
    return (
      <JobRow
        compared={compareIds.includes(job.id)}
        index={index}
        job={job}
        matchProps={{ breakdown: matches.byJobId.get(job.id), hasProfile: matches.hasProfile, isLoading: matches.isPending }}
        onSelect={() => selectJob(job.id)}
        selected={selectedId === job.id}
        tabIndex={selectedId === job.id || (selectedId === null && index === 0) ? 0 : -1}
        total={jobs.length}
      />
    );
  }

  const showEnd = isCatalogReady && jobs.length > 0 && nextCursor === null && !isFetching && errorMessage === null;

  return (
    <div aria-busy={isFetching} aria-label={t("searchResults")} className="feed" ref={scrollRef} role="region">
      {isInitialLoading && jobs.length === 0 ? <SkeletonRows count={8} /> : null}
      {isCatalogReady && !isFetching && !errorMessage && jobs.length === 0 ? (
        <EmptyState actions={emptyActions} icon={<SearchX aria-hidden="true" />} title={t("empty")}>
          {t("emptyHint")}
        </EmptyState>
      ) : null}
      {jobs.length > 0 ? (
        virtualize ? (
          <div aria-label={t("jobsList")} className="relative w-full" data-virtualized="true" role="list" style={{ height: virtualizer.getTotalSize() }}>
            {virtualRows.map((virtualRow) => {
              const job = jobs[virtualRow.index];
              return (
                <div
                  className="absolute left-0 top-0 w-full"
                  data-index={virtualRow.index}
                  key={virtualRow.key}
                  ref={virtualizer.measureElement}
                  role="presentation"
                  style={{ transform: `translateY(${virtualRow.start}px)` }}
                >
                  {job ? row(job, virtualRow.index) : null}
                </div>
              );
            })}
          </div>
        ) : (
          <div aria-label={t("jobsList")} role="list">
            {jobs.map((job, index) => (
              <div key={job.id} role="presentation">
                {row(job, index)}
              </div>
            ))}
          </div>
        )
      ) : null}
      {isFetchingNextPage ? <SkeletonRows count={3} /> : null}
      {isFetchingNextPage ? (
        <p aria-live="polite" className="sr-only" role="status">
          {t("nextPageLoading")}
        </p>
      ) : null}
      {showEnd ? (
        <p className="px-5 py-5 text-center text-[12px] text-[var(--text-tertiary)]" data-testid="end-of-results">
          {t("endOfResults")}
        </p>
      ) : null}
    </div>
  );
}
