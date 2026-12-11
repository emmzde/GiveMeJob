import { useQueryClient } from "@tanstack/react-query";
import type { InfiniteData } from "@tanstack/react-query";
import { BellPlus, Columns3, RotateCcw, Search, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { FormEvent } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { toast } from "@/app/store/toastStore";
import { Button } from "@/components/ui/button";
import { Kbd, Progress } from "@/components/ui/controls";
import { useTrackJob } from "@/features/board/hooks";
import { catalogStageLabel, isCatalogReady, isCatalogWorking } from "@/features/catalog/catalogStatus";
import type { CatalogViewState } from "@/features/catalog/catalogStatus";
import { Feed } from "@/features/feed/components/Feed";
import { FilterBar } from "@/features/feed/components/FilterBar";
import { SaveSearchDialog } from "@/features/feed/SaveSearchDialog";
import { searchPageQueryKey, useSearchPage } from "@/features/feed/hooks/useSearchPage";
import { getActiveFilterChips } from "@/features/feed/activeFilterChips";
import { createSearchDraft, searchDraftToQuery } from "@/features/feed/searchDraft";
import type { SearchDraft } from "@/features/feed/searchDraft";
import { searchSortLabels } from "@/features/feed/searchLabels";
import { flattenUniqueJobs } from "@/features/feed/searchPages";
import { JobDetail } from "@/features/job/components/JobDetail";
import { useSyncStatus } from "@/features/sync/hooks";
import type { CatalogStatus, JobSearchPage, SearchCursor, SearchQuery, SearchSort } from "@/lib/catalog";
import { formatNumber, formatRelative } from "@/lib/format";
import { t, tf } from "@/lib/i18n";
import { isEditableTarget } from "@/lib/keyboard";

interface SearchScreenProps {
  active: boolean;
  catalog: CatalogViewState;
  recoverCatalog(): Promise<CatalogStatus>;
  isRecovering: boolean;
}

function queriesEqual(left: SearchQuery, right: SearchQuery): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

const SORTS: SearchSort[] = ["relevance", "newest", "salary"];

export function SearchScreen({ active, catalog, recoverCatalog, isRecovering }: SearchScreenProps) {
  const [draft, setDraft] = useState<SearchDraft>(() => createSearchDraft());
  const [committedQuery, setCommittedQuery] = useState<SearchQuery>(() => searchDraftToQuery(createSearchDraft()));
  const [retainedQuery, setRetainedQuery] = useState<SearchQuery | null>(null);
  const [interacted, setInteracted] = useState(false);
  const [saveOpen, setSaveOpen] = useState(false);
  const [activeSavedSearch, setActiveSavedSearch] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const queryClient = useQueryClient();
  const selectedId = useAppUiStore((state) => state.selectedId);
  const detailOpen = useAppUiStore((state) => state.detailOpen);
  const setDetailOpen = useAppUiStore((state) => state.setDetailOpen);
  const compareIds = useAppUiStore((state) => state.compareIds);
  const clearCompare = useAppUiStore((state) => state.clearCompare);
  const setCompareOpen = useAppUiStore((state) => state.setCompareOpen);
  const consumePendingSearch = useAppUiStore((state) => state.consumePendingSearch);
  const track = useTrackJob();
  const sync = useSyncStatus();
  const ready = isCatalogReady(catalog);
  const working = isCatalogWorking(catalog);
  const search = useSearchPage(committedQuery, ready);
  const retainedData =
    search.isError && retainedQuery
      ? queryClient.getQueryData<InfiniteData<JobSearchPage, SearchCursor | undefined>>(
          searchPageQueryKey(retainedQuery),
        )
      : undefined;
  const data = search.data ?? retainedData;
  const pages = useMemo(() => data?.pages ?? [], [data]);
  const jobs = useMemo(() => flattenUniqueJobs(pages), [pages]);
  const nextCursor = search.isPlaceholderData || search.isError ? null : (pages.at(-1)?.nextCursor ?? null);
  const suggestion = search.isError || search.isPlaceholderData ? null : (pages[0]?.suggestion ?? null);
  const total = pages[0]?.total ?? jobs.length;
  const fetchNextPageOnce = search.fetchNextPageOnce;
  const loadMore = useCallback(() => void fetchNextPageOnce(), [fetchNextPageOnce]);
  const searchError = search.isError ? t(interacted ? "submitSearchError" : "initialSearchError") : null;

  const commit = useCallback(
    (next: SearchDraft, refetchEqual: boolean) => {
      const nextQuery = searchDraftToQuery(next);
      setInteracted(true);
      if (queriesEqual(nextQuery, committedQuery)) {
        if (refetchEqual) void search.refetch();
        return;
      }
      if (search.data !== undefined && !search.isPlaceholderData) setRetainedQuery(committedQuery);
      useAppUiStore.setState({ selectedId: null });
      setCommittedQuery(nextQuery);
    },
    [committedQuery, search],
  );

  useEffect(
    () =>
      useAppUiStore.subscribe(({ pendingSearch }, previous) => {
        if (!pendingSearch || previous.pendingSearch === pendingSearch) return;
        setDraft(pendingSearch.draft);
        setActiveSavedSearch(pendingSearch.savedSearchId);
        commit(pendingSearch.draft, false);
        consumePendingSearch();
        if (pendingSearch.savedSearchId === null && pendingSearch.draft.text === "") {
          requestAnimationFrame(() => inputRef.current?.focus());
        }
      }),
    [commit, consumePendingSearch],
  );

  useEffect(() => {
    if (pages.length === 0 || search.isPlaceholderData || search.isError) return;
    if (selectedId === null && jobs.length) {
      useAppUiStore.setState({ selectedId: jobs[0]?.id ?? null });
    }
  }, [jobs, pages.length, search.isError, search.isPlaceholderData, selectedId]);

  useEffect(() => {
    if (!active) return;
    function onKey(event: KeyboardEvent): void {
      if (event.ctrlKey || event.altKey || event.metaKey || isEditableTarget(event.target)) return;
      if (document.querySelector('[role="dialog"][aria-modal="true"], [role="menu"]')) return;
      if (event.key === "/" && ready) {
        event.preventDefault();
        inputRef.current?.focus();
      } else if (event.key.toLocaleLowerCase("en-US") === "s" && selectedId) {
        event.preventDefault();
        track.mutate({ jobId: selectedId }, { onSuccess: () => toast(t("trackedToast"), { tone: "good" }) });
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, ready, selectedId, track]);

  function submit(event: FormEvent<HTMLFormElement>): void {
    event.preventDefault();
    if (!ready || search.isFetching) return;
    setActiveSavedSearch(null);
    commit(draft, true);
  }

  function changeFilters(next: SearchDraft): void {
    setDraft(next);
    setActiveSavedSearch(null);
    commit(next, false);
  }

  const hasFilters = getActiveFilterChips(draft).length > 0 || draft.text !== "";
  const detailVisible = detailOpen && (selectedId !== null || jobs.length > 0);

  return (
    <section aria-label={t("navSearch")} className="screen" hidden={!active}>
      <div className="jobs-layout">
        <div className="jobs-main">
          <form className="searchbar" onSubmit={submit} role="search">
            <label className="input-group">
              <Search aria-hidden="true" />
              <span className="sr-only">{t("searchPlaceholder")}</span>
              <input
                aria-describedby="search-syntax-hint"
                disabled={!ready}
                id="catalog-search-input"
                onChange={(event) => {
                  setDraft({ ...draft, text: event.target.value });
                  setActiveSavedSearch(null);
                }}
                onKeyDown={(event) => {
                  if (event.key === "Escape") event.currentTarget.blur();
                }}
                placeholder={t("searchPlaceholder")}
                ref={inputRef}
                value={draft.text}
              />
              {draft.text ? (
                <button
                  aria-label={t("clearSearch")}
                  className="text-[var(--text-tertiary)] hover:text-[var(--text)]"
                  onClick={() => changeFilters({ ...draft, text: "" })}
                  type="button"
                >
                  <X aria-hidden="true" />
                </button>
              ) : (
                <Kbd>/</Kbd>
              )}
            </label>
            <Button disabled={!ready || search.isFetching} type="submit" variant="primary">
              {t("search")}
            </Button>
            <p className="sr-only" id="search-syntax-hint">
              {t("searchSyntaxHint")}
            </p>
          </form>
          <FilterBar disabled={!ready} draft={draft} onChange={changeFilters} />
          {catalog.status && working ? (
            <div className="grid gap-1.5 border-b border-[var(--line)] px-5 py-2.5" role="status" aria-live="polite">
              <div className="flex justify-between text-[12px] text-[var(--text-secondary)]">
                <span>{catalogStageLabel(catalog.status)}</span>
                <span className="tabular">{catalog.status.progress}%</span>
              </div>
              <Progress label={t("catalogProgress")} value={catalog.status.progress} />
            </div>
          ) : null}
          {catalog.isError || catalog.status?.state === "missing" || catalog.status?.state === "error" ? (
            <div className="callout callout-bad mx-5 my-3">
              <span className="grid gap-2">
                <strong>{t("catalogError")}</strong>
                <span>{catalog.status?.message ?? t("catalogErrorHint")}</span>
                <span>
                  <Button
                    disabled={isRecovering}
                    onClick={() => void recoverCatalog().catch(() => undefined)}
                    size="sm"
                  >
                    <RotateCcw aria-hidden="true" />
                    {isRecovering ? t("catalogRetrying") : t("catalogRetry")}
                  </Button>
                </span>
              </span>
            </div>
          ) : null}
          <div className="results-meta">
            <p aria-atomic="true" aria-live="polite" className="m-0 tabular" role="status">
              {working || (search.isPending && jobs.length === 0)
                ? t("catalogPreparingSearch")
                : `${formatNumber(total)} ${t("resultsFound")}`}
            </p>
            {sync.data?.lastSuccessAt ? (
              <span className="faint" title={t("lastSyncHint")}>
                {tf("libraryUpdated", { when: formatRelative(sync.data.lastSuccessAt) ?? "" })}
              </span>
            ) : null}
            {suggestion ? (
              <span>
                {t("typoSuggestion")}:{" "}
                <button
                  className="link-button"
                  onClick={() => changeFilters({ ...draft, text: suggestion })}
                  type="button"
                >
                  {suggestion}
                </button>
              </span>
            ) : null}
            <span className="spacer" />
            <label className="flex items-center gap-1.5">
              <span className="faint">{t("sort")}</span>
              <select
                aria-label={t("sort")}
                className="select h-6 w-auto py-0 text-[12px]"
                disabled={!ready || search.isFetching}
                onChange={(event) => changeFilters({ ...draft, sort: event.target.value as SearchSort })}
                value={draft.sort}
              >
                {SORTS.map((sort) => (
                  <option key={sort} value={sort}>
                    {searchSortLabels[sort]}
                  </option>
                ))}
              </select>
            </label>
            <Button
              disabled={!ready || !hasFilters}
              onClick={() => setSaveOpen(true)}
              size="sm"
              title={t("saveSearchHint")}
            >
              <BellPlus aria-hidden="true" />
              {activeSavedSearch ? t("savedSearchActive") : t("saveSearch")}
            </Button>
          </div>
          {searchError ? (
            <p className="callout callout-bad mx-5 my-3" role="alert">
              {searchError}
            </p>
          ) : null}
          <div className="relative flex min-h-0 flex-1 flex-col">
            <Feed
              active={active}
              canLoadNextPage={ready && nextCursor !== null && !search.isFetching && !search.isFetchingNextPage}
              emptyActions={
                hasFilters ? (
                  <Button onClick={() => changeFilters(createSearchDraft({ sort: draft.sort }))} size="sm">
                    {t("clearAllFilters")}
                  </Button>
                ) : undefined
              }
              errorMessage={searchError}
              isCatalogReady={ready}
              isFetching={search.isFetching}
              isFetchingNextPage={search.isFetchingNextPage}
              isInitialLoading={jobs.length === 0 && (working || (ready && search.isPending))}
              jobs={jobs}
              nextCursor={nextCursor}
              onLoadMore={loadMore}
            />
            {compareIds.length > 0 ? (
              <div className="compare-tray" role="region" aria-label={t("comparison")}>
                <Columns3 aria-hidden="true" className="size-4 text-[var(--text-tertiary)]" />
                <span className="tabular">{tf("compareSelected", { count: compareIds.length })}</span>
                <span className="faint">{t("compareTrayHint")}</span>
                <span className="ml-auto flex gap-1.5">
                  <Button onClick={clearCompare} size="sm" variant="ghost">
                    {t("clear")}
                  </Button>
                  <Button
                    disabled={compareIds.length < 2}
                    onClick={() => setCompareOpen(true)}
                    size="sm"
                    variant="primary"
                  >
                    {t("compareOpen")}
                  </Button>
                </span>
              </div>
            ) : null}
          </div>
        </div>
        {detailVisible ? (
          <JobDetail
            active={active}
            jobId={selectedId}
            key={selectedId ?? "none"}
            onClose={() => setDetailOpen(false)}
          />
        ) : null}
      </div>
      <SaveSearchDialog
        draft={draft}
        onClose={() => setSaveOpen(false)}
        onSaved={(id) => setActiveSavedSearch(id)}
        open={saveOpen}
      />
    </section>
  );
}
