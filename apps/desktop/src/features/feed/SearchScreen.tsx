import { useQueryClient } from "@tanstack/react-query";
import type { InfiniteData } from "@tanstack/react-query";
import {
  ArrowDownWideNarrow,
  BellPlus,
  BookmarkCheck,
  CornerDownLeft,
  PanelRight,
  RotateCcw,
  Search,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { FormEvent } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { toast } from "@/app/store/toastStore";
import { Button } from "@/components/ui/button";
import { Kbd, Progress } from "@/components/ui/controls";
import { useTrackJob } from "@/features/board/hooks";
import { CompareTray } from "@/features/compare/CompareTray";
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
import { useStartSync, useSyncStatus } from "@/features/sync/hooks";
import { jobText } from "@/features/sync/presentation";
import { MAX_QUERY_LENGTH } from "@/lib/catalog";
import type { CatalogStatus, JobSearchPage, SearchCursor, SearchQuery, SearchSort } from "@/lib/catalog";
import { formatDate, formatNumber, plural } from "@/lib/format";
import { t } from "@/lib/i18n";
import { isEditableTarget, shortcutKey } from "@/lib/keyboard";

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
  const activeSavedSearch = useAppUiStore((state) => state.activeSearchId);
  function setActiveSavedSearch(activeSearchId: string | null) {
    useAppUiStore.setState({ activeSearchId });
  }
  const layoutRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const queryClient = useQueryClient();
  const selectedId = useAppUiStore((state) => state.selectedId);
  const detailOpen = useAppUiStore((state) => state.detailOpen);
  const setDetailOpen = useAppUiStore((state) => state.setDetailOpen);
  const consumePendingSearch = useAppUiStore((state) => state.consumePendingSearch);
  const track = useTrackJob();
  const sync = useStartSync();
  const syncStatus = useSyncStatus().data;
  const openSettings = useAppUiStore((state) => state.openSettings);
  const selectJob = useAppUiStore((state) => state.selectJob);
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
        commit(pendingSearch.draft, false);
        consumePendingSearch();
        if (pendingSearch.savedSearchId === null && pendingSearch.draft.text === "") {
          requestAnimationFrame(() => inputRef.current?.focus());
        }
      }),
    [commit, consumePendingSearch],
  );

  useEffect(() => {
    if (!active || pages.length === 0 || search.isPlaceholderData || search.isError) return;
    if (selectedId === null && jobs.length) {
      // A compact inspector replaces the results. Don't open it for an automatic selection.
      const width = layoutRef.current?.clientWidth ?? 0;
      useAppUiStore.setState({
        selectedId: jobs[0]?.id ?? null,
        ...(width > 0 && width < 780 ? { detailOpen: false } : {}),
      });
    }
  }, [active, jobs, pages.length, search.isError, search.isPlaceholderData, selectedId]);

  useEffect(() => {
    if (!active) return;
    function onKey(event: KeyboardEvent): void {
      if (
        useAppUiStore.getState().emmyExpanded ||
        (event.target instanceof Element && event.target.closest(".emmy-panel"))
      )
        return;
      if (event.defaultPrevented || event.ctrlKey || event.altKey || event.metaKey || isEditableTarget(event.target))
        return;
      if (document.querySelector('[role="dialog"], [role="menu"]')) return;
      if (shortcutKey(event) === "/" && ready) {
        event.preventDefault();
        if (layoutRef.current && layoutRef.current.clientWidth < 780) setDetailOpen(false);
        requestAnimationFrame(() => inputRef.current?.focus());
      } else if (shortcutKey(event) === "s" && selectedId) {
        event.preventDefault();
        track.mutate({ jobId: selectedId }, { onSuccess: () => toast(t("trackedToast"), { tone: "good" }) });
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, ready, selectedId, setDetailOpen, track]);

  function submit(event: FormEvent<HTMLFormElement>): void {
    event.preventDefault();
    if (!ready) return;
    commit(draft, true);
  }

  function changeFilters(next: SearchDraft): void {
    setDraft(next);
    setActiveSavedSearch(null);
    commit(next, false);
  }

  const hasFilters = getActiveFilterChips(draft).length > 0 || draft.text.trim() !== "";
  const selectedIndex = jobs.findIndex((j) => j.id === selectedId);
  const detailVisible = detailOpen && selectedId !== null;
  const needsSync = ready && !hasFilters && data !== undefined && jobs.length === 0
    && catalog.status?.totalJobs === 0 && !catalog.status.sourceFrozenAt && !syncStatus?.lastSuccessAt;
  const frozen = formatDate(catalog.status?.sourceFrozenAt);

  function closeInspector() {
    setDetailOpen(false);
    requestAnimationFrame(() => {
      const row = layoutRef.current?.querySelector<HTMLButtonElement>('.job-row[aria-current="true"]');
      (row ?? inputRef.current)?.focus();
    });
  }

  return (
    <section aria-label={t("navSearch")} className="screen" hidden={!active}>
      <div className="jobs-layout" data-inspecting={detailVisible} ref={layoutRef}>
        <div className="jobs-main">
          <header className="screen-header jobs-header">
            <h1 className="screen-title">{t("jobs")}</h1>
            <div role="status" aria-live="polite" className="result-count tabular">
              {working || (ready && search.isPending) ? (
                <span className="spinner" aria-label={t("catalogPreparingSearch")} />
              ) : ready && data ? (
                <span title={t("searchResults")}>
                  {formatNumber(total)}
                  <span className="sr-only">
                    {" "}
                    {plural(total, { one: t("vacancyOne"), few: t("vacancyFew"), many: t("vacancyMany") })}
                  </span>
                </span>
              ) : null}
            </div>
            <div className="screen-actions">
              <Button
                aria-label={activeSavedSearch ? t("savedSearchActive") : t("saveSearch")}
                disabled={!ready || !hasFilters}
                onClick={() => setSaveOpen(true)}
                variant="ghost"
                title={t("saveSearchHint")}
              >
                {activeSavedSearch ? <BookmarkCheck aria-hidden /> : <BellPlus aria-hidden />}
                <span>{activeSavedSearch ? t("savedSearchActive") : t("saveSearch")}</span>
              </Button>

              <span className="action-divider" />
              <Button
                aria-label={t(detailVisible ? "listOnly" : "splitView")}
                title={t(detailVisible ? "listOnly" : "splitView")}
                aria-pressed={detailVisible}
                disabled={!selectedId}
                onClick={() => setDetailOpen(!detailVisible)}
                variant="ghost"
                icon
              >
                <PanelRight aria-hidden />
              </Button>
            </div>
          </header>
          <form className="searchbar" onSubmit={submit} role="search">
            <div className="input-group">
              <Search aria-hidden="true" />
              <label className="sr-only" htmlFor="catalog-search-input">{t("searchPlaceholder")}</label>
              <input
                aria-describedby="search-syntax-hint"
                aria-keyshortcuts="/"
                disabled={!ready}
                id="catalog-search-input"
                maxLength={MAX_QUERY_LENGTH}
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
                  className="search-clear"
                  onClick={() => {
                    changeFilters({ ...draft, text: "" });
                    inputRef.current?.focus();
                  }}
                  type="button"
                >
                  <X aria-hidden="true" />
                </button>
              ) : (
                <Kbd>/</Kbd>
              )}
            </div>
            <Button
              disabled={!ready || (search.isFetching && draft.text.trim() === committedQuery.text)}
              type="submit"
              variant="primary"
            >
              {t("search")}
              {search.isFetching && !search.isFetchingNextPage ? (
                <span className="spinner" />
              ) : (
                <CornerDownLeft aria-hidden />
              )}
            </Button>
            <p className="sr-only" id="search-syntax-hint">
              {t("searchSyntaxHint")}
            </p>
          </form>
          <FilterBar disabled={!ready} draft={draft} onChange={changeFilters}>
            <label className="sort-by" title={`${t("sort")}: ${searchSortLabels[draft.sort]}`}>
              <ArrowDownWideNarrow size={17} aria-hidden />
              <select
                aria-label={t("sort")}
                className="select"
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
          </FilterBar>
          {ready && frozen && !syncStatus?.lastSuccessAt && jobs.length > 0 && (
            <div className="snapshot-banner">
              <span>{jobText("archive")} · {frozen} · {jobText("archiveHint")}</span>
              <button className="link-button" type="button" onClick={() => openSettings("sources")}>
                {t("syncOpenSources")}
              </button>
            </div>
          )}
          {catalog.status && working ? (
            <div className="grid gap-1.5 border-b border-[var(--line)] px-5 py-2.5" role="status" aria-live="polite">
              <div className="flex justify-between text-[13px] text-[var(--text-secondary)]">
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
          {suggestion ? (
            <div className="results-meta">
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
            </div>
          ) : null}
          {searchError ? (
            <p className="callout callout-bad mx-5 my-3" role="alert">
              {searchError}
            </p>
          ) : null}
          <div className="jobs-results">
            <Feed
              active={active}
              canLoadNextPage={ready && nextCursor !== null && !search.isFetching && !search.isFetchingNextPage}
              emptyTitle={needsSync ? syncStatus?.running ? t("syncing") : jobText("firstSync") : undefined}
              emptyHint={needsSync ? syncStatus?.running ? jobText("waiting") : jobText("firstSyncHint") : undefined}
              emptyActions={
                needsSync ? (
                  <>
                    <Button disabled={sync.isPending || syncStatus?.running} onClick={() => sync.mutate()} variant="primary">
                      {t("syncNow")}
                    </Button>
                    <Button onClick={() => openSettings("sources")}>{t("syncOpenSources")}</Button>
                  </>
                ) : hasFilters ? (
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
            <CompareTray />
          </div>
        </div>
        <JobDetail
          active={active}
          open={detailVisible}
          updating={detailOpen && selectedId === null && jobs.length > 0 && !search.isError}
          jobId={selectedId}
          position={selectedIndex >= 0 ? { index: selectedIndex, total } : undefined}
          onPrevious={selectedIndex > 0 ? () => selectJob(jobs[selectedIndex - 1]!.id) : undefined}
          onNext={
            selectedIndex >= 0 && selectedIndex < jobs.length - 1
              ? () => selectJob(jobs[selectedIndex + 1]!.id)
              : undefined
          }
          onClose={closeInspector}
        />
      </div>
      <SaveSearchDialog
        draft={draft}
        onClose={() => setSaveOpen(false)}
        onSaved={(id) => {
          setActiveSavedSearch(id);
          commit(draft, false);
        }}
        savedId={activeSavedSearch}
        key={String(saveOpen) + activeSavedSearch}
        open={saveOpen}
      />
    </section>
  );
}
