import { useVirtualizer } from "@tanstack/react-virtual";
import { SearchX } from "lucide-react";
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { SourceCredit } from "@/components/SourceCredit";
import { CompanyAvatar } from "@/components/ui/company-avatar";
import { EmptyState } from "@/components/ui/controls";
import { freshnessDot } from "@/features/feed/freshness";
import { formatSalaryRange, normalizeJobTitle } from "@/features/feed/jobPresentation";
import { formatSourceLabel, remoteModeLabels } from "@/features/feed/searchLabels";
import { jobText } from "@/features/sync/presentation";
import { MatchScore } from "@/features/match/MatchScore";
import { useJobMatches } from "@/features/match/hooks";
import { SEARCH_PAGE_SIZE, type JobSummary, type SearchCursor } from "@/lib/catalog";
import { daysSince, formatAge, formatDate } from "@/lib/format";
import { t } from "@/lib/i18n";
import { isEditableTarget, shortcutKey } from "@/lib/keyboard";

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
  emptyTitle?: string;
  emptyHint?: string;
}

// Fixed-height rows, including the separator. Keep in sync with --row-height.
const ROW_HEIGHT = 72;
const LOAD_MORE_THRESHOLD = 6;

function isNewJob(job: JobSummary): boolean {
  const posted = daysSince(job.postedAt);
  return job.status === "active" && posted !== null && posted >= 0 && posted <= 2;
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
  const title = normalizeJobTitle(job.title);
  const dot = freshnessDot(job);
  const posted = formatAge(job.postedAt);
  const unavailable = job.status === "stale" || job.status === "closed";
  const source = formatSourceLabel(job.source);
  return (
    <div className="job-row-slot" aria-posinset={index + 1} aria-setsize={total} role="listitem">
      <button
        aria-current={selected ? "true" : undefined}
        className="job-row"
        data-compared={compared}
        data-status={job.status}
        data-job-id={job.id}
        onClick={onSelect}
        tabIndex={tabIndex}
        type="button"
      >
        <CompanyAvatar name={job.company} />
        <span className="job-row-main">
          <span className="job-row-title" title={title}>
            {title}
          </span>
          <span
            className="job-row-sub"
            title={job.remoteMode ? `${job.company} · ${remoteModeLabels[job.remoteMode]}` : job.company}
          >
            <span className="job-row-credit" aria-hidden="true">{source}</span>
            <span className="job-row-company">{job.company}</span>
            {unavailable && (
              <span className="job-row-availability" title={dot.label}>
                {jobText(job.status === "closed" ? "closed" : "stale")}
              </span>
            )}
            {job.remoteMode ? <span className="faint">{remoteModeLabels[job.remoteMode]}</span> : null}
            {isNewJob(job) ? <span className="job-new">{t("newBadge")}</span> : null}
          </span>
        </span>
        <span className="job-row-col job-row-location" title={job.locationText ?? undefined}>
          {job.locationText || "—"}
        </span>
        <span className="job-row-meta">
          <span
            className="job-row-col job-row-salary"
            title={salary ?? t("salaryNotSpecified")}
            data-empty={salary === null}
          >
            {salary ?? t("salaryNotSpecified")}
          </span>
          <span className="job-row-posted" title={`${dot.label} · ${formatDate(job.postedAt) ?? jobText("noDate")}`}>
            <span className={`dot ${dot.tone}`} aria-hidden="true" />
            <span>{posted ?? "—"}</span>
            <span className="sr-only">{dot.label}</span>
          </span>
        </span>
        <MatchScore {...matchProps} />
      </button>
      <SourceCredit
        source={job.source}
        jobId={job.id}
        className="job-source-link"
        tabIndex={tabIndex}
      />
    </div>
  );
}

// Don't reformat the entire visible window for each scroll tick or search keystroke.
// The inbox still supplies its own selection handler to the public JobRow.
type CatalogRowProps = Omit<Parameters<typeof JobRow>[0], "matchProps" | "onSelect"> &
  Parameters<typeof MatchScore>[0];

const CatalogRow = memo(function CatalogRow({ breakdown, hasProfile, isLoading, ...row }: CatalogRowProps) {
  useAppUiStore((state) => state.language);
  const selectJob = useAppUiStore((state) => state.selectJob);
  return (
    <JobRow
      {...row}
      matchProps={{ breakdown, hasProfile, isLoading }}
      onSelect={() => selectJob(row.job.id)}
    />
  );
});

// One cursor per list, never one animation per recycled row. Jump straight
// to distant targets (Home/End, page navigation) instead of sweeping the list.
function SelectionRail({ index }: { index: number }) {
  const [cursor, setCursor] = useState({ index, slide: false });
  if (cursor.index !== index) {
    setCursor({ index, slide: cursor.index >= 0 && Math.abs(cursor.index - index) <= 4 });
  }
  if (index < 0) return null;
  return (
    <span
      aria-hidden="true"
      className="job-selection-rail"
      data-slide={cursor.slide}
      style={{ transform: `translateY(${index * ROW_HEIGHT}px)` }}
    />
  );
}

function SkeletonRows({ count }: { count: number }) {
  return (
    <div aria-hidden="true" data-testid="feed-skeleton">
      {Array.from({ length: count }, (_, index) => (
        <div className="job-row" key={index}>
          <span className="skeleton size-9" />
          <span className="grid gap-1.5">
            <span className="skeleton h-3 w-3/5" />
            <span className="skeleton h-2.5 w-2/5" />
          </span>
          <span className="skeleton h-3 w-2/3 justify-self-end job-row-meta" />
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
  emptyTitle,
  emptyHint,
}: FeedProps) {
  const selectedId = useAppUiStore((state) => state.selectedId);
  const selectJob = useAppUiStore((state) => state.selectJob);
  const compareIds = useAppUiStore((state) => state.compareIds);
  const jobIds = useMemo(() => jobs.map((job) => job.id), [jobs]);
  const selectedIndex = useMemo(() => selectedId ? jobIds.indexOf(selectedId) : -1, [jobIds, selectedId]);
  const scrollRef = useRef<HTMLDivElement>(null);
  const requestedCursor = useRef<SearchCursor | null>(null);
  // Keep the same scroll element and offset from the first full page onward.
  const virtualize = jobs.length >= SEARCH_PAGE_SIZE;
  const getItemKey = useCallback((index: number) => jobs[index]?.id ?? index, [jobs]);
  // TanStack Virtual intentionally exposes mutable measurement methods.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: jobs.length,
    enabled: virtualize,
    estimateSize: () => ROW_HEIGHT,
    getItemKey,
    getScrollElement: () => scrollRef.current,
    initialRect: { height: 720, width: 720 },
    overscan: 8,
  });
  const firstId = jobs[0]?.id;
  useLayoutEffect(() => {
    if (scrollRef.current) scrollRef.current.scrollTop = 0;
    requestedCursor.current = null;
  }, [firstId]);
  const revealed = useRef<string | null>(null);
  const focusRequest = useRef<string | null>(null);
  const virtualRows = virtualizer.getVirtualItems();
  const firstIndex = virtualRows[0]?.index;
  const lastIndex = virtualRows.at(-1)?.index;
  // Scroll once, then transfer focus when the virtual row actually mounts.
  // Inspector navigation changes the selection without stealing its own focus.
  useLayoutEffect(() => {
    if (!active || !selectedId) {
      revealed.current = null;
      focusRequest.current = null;
      return;
    }
    if (selectedId !== revealed.current) {
      if (selectedIndex < 0) return;
      revealed.current = selectedId;
      if (virtualize) virtualizer.scrollToIndex(selectedIndex, { align: "auto" });
      else scrollRef.current?.querySelector('[aria-current="true"]')?.scrollIntoView?.({ block: "nearest" });
    }
    if (focusRequest.current !== selectedId) return;
    const row = scrollRef.current?.querySelector<HTMLButtonElement>('[aria-current="true"]');
    if (row) {
      focusRequest.current = null;
      row.focus({ preventScroll: true });
    }
  }, [active, selectedId, selectedIndex, virtualize, virtualizer, firstIndex, lastIndex]);

  const matches = useJobMatches(jobIds, firstIndex ?? 0, virtualize ? (lastIndex ?? -1) : jobs.length - 1);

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
      if (
        useAppUiStore.getState().emmyExpanded ||
        (event.target instanceof Element && event.target.closest(".emmy-panel, .jobs-detail"))
      )
        return;
      if (event.defaultPrevented || event.ctrlKey || event.altKey || event.metaKey || isEditableTarget(event.target))
        return;
      if (document.querySelector('[role="dialog"], [role="menu"]')) return;
      const inList = scrollRef.current?.contains(document.activeElement);
      const key = shortcutKey(event);
      if (jobs.length === 0 || (!inList && key !== "j" && key !== "k")) return;
      const { selectedId, detailOpen } = useAppUiStore.getState();
      const current = jobs.findIndex((job) => job.id === selectedId);
      let target: number;
      if (key === "j" || event.key === "ArrowDown") target = current + 1;
      else if (key === "k" || event.key === "ArrowUp") target = current - 1;
      else if (event.key === "Home") target = 0;
      else if (event.key === "End") target = jobs.length - 1;
      else if (event.key === "PageDown" || event.key === "PageUp") {
        const size = Math.max(1, Math.floor((scrollRef.current?.clientHeight ?? 0) / ROW_HEIGHT));
        target = current + (event.key === "PageDown" ? size : -size);
      } else return;
      event.preventDefault();
      const nextIndex = Math.max(0, Math.min(jobs.length - 1, target));
      const next = jobs[nextIndex];
      if (!next || next.id === selectedId) return;
      focusRequest.current = next.id;
      // In list-only mode Enter opens the inspector; arrows only move the cursor.
      if (detailOpen) selectJob(next.id);
      else useAppUiStore.setState({ selectedId: next.id });
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, jobs, selectJob]);

  function row(job: JobSummary, index: number) {
    const breakdown = matches.byJobId.get(job.id);
    return (
      <CatalogRow
        compared={compareIds.includes(job.id)}
        index={index}
        job={job}
        breakdown={breakdown}
        hasProfile={matches.hasProfile}
        isLoading={!breakdown && matches.isPending}
        selected={selectedId === job.id}
        tabIndex={selectedId === job.id || (selectedId === null && index === 0) ? 0 : -1}
        total={jobs.length}
      />
    );
  }

  const showEnd = isCatalogReady && jobs.length > 0 && nextCursor === null && !isFetching && errorMessage === null;

  return (
    <>
      {jobs.length > 0 && (
        <div className="job-columns" aria-hidden="true" data-profile={matches.hasProfile}>
          <span className="job-column-role">{t("vacancyColumn")}</span>
          <span className="job-row-location">{t("location")}</span>
          <span className="job-column-meta">{t("salaryAndDateColumn")}</span>
          {matches.hasProfile && <span>{t("matchLabel")}</span>}
        </div>
      )}
      <div
        data-profile={matches.hasProfile}
        aria-busy={isFetching}
        aria-label={t("searchResults")}
        className="feed"
        ref={scrollRef}
        role="region"
      >
        {isInitialLoading && jobs.length === 0 ? <SkeletonRows count={8} /> : null}
        {isCatalogReady && !isFetching && !errorMessage && jobs.length === 0 ? (
          <EmptyState actions={emptyActions} icon={<SearchX aria-hidden="true" />} title={emptyTitle ?? t("empty")}>
            {emptyHint ?? t("emptyHint")}
          </EmptyState>
        ) : null}
        {jobs.length > 0 ? (
          virtualize ? (
            <div
              aria-label={t("jobsList")}
              className="job-list relative w-full"
              data-virtualized="true"
              role="list"
              style={{ height: virtualizer.getTotalSize() }}
            >
              <SelectionRail index={selectedIndex} key={firstId} />
              {virtualRows.map((virtualRow) => {
                const job = jobs[virtualRow.index];
                return (
                  <div
                    className="absolute left-0 top-0 w-full"
                    data-index={virtualRow.index}
                    key={virtualRow.key}
                    role="presentation"
                    style={{ transform: `translateY(${virtualRow.start}px)` }}
                  >
                    {job ? row(job, virtualRow.index) : null}
                  </div>
                );
              })}
            </div>
          ) : (
            <div aria-label={t("jobsList")} className="job-list relative" role="list">
              <SelectionRail index={selectedIndex} key={firstId} />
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
          <p className="px-5 py-5 text-center text-[13px] text-[var(--text-tertiary)]" data-testid="end-of-results">
            {t("endOfResults")}
          </p>
        ) : null}
      </div>
    </>
  );
}
