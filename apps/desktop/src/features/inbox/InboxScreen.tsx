import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Bell, BellOff, CheckCheck, RefreshCw, Search, Trash2 } from "lucide-react";
import { useState } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { toast } from "@/app/store/toastStore";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/controls";
import { Dialog } from "@/components/ui/dialog";
import { ResourceState } from "@/components/ui/resource";
import { JobRow } from "@/features/feed/components/Feed";
import { getActiveFilterChips } from "@/features/feed/activeFilterChips";
import { createSearchDraft } from "@/features/feed/searchDraft";
import type { SearchDraft } from "@/features/feed/searchDraft";
import { JobDetail } from "@/features/job/components/JobDetail";
import { jobText } from "@/features/sync/presentation";
import { formatRelative } from "@/lib/format";
import { t, tf } from "@/lib/i18n";
import { workspaceApi, workspaceKeys } from "@/lib/workspace";
import type { SavedSearch } from "@/lib/workspace";

function draftFor(saved: SavedSearch): SearchDraft {
  return createSearchDraft({
    text: saved.query.text,
    skills: saved.query.skills,
    locations: saved.query.locations,
    remoteModes: saved.query.remoteModes,
    seniorities: saved.query.seniorities,
    employmentTypes: saved.query.employmentTypes,
    salaryMinUsdYear: saved.query.salaryMinUsdYear,
    salaryKnownOnly: saved.query.salaryKnownOnly,
    companies: saved.query.companies ?? [],
    sources: saved.query.sources,
    sort: saved.query.sort,
    freshness: saved.query.freshness ?? "open",
    postedWithinDays: saved.query.postedWithinDays,
  });
}

export function InboxScreen() {
  const queryClient = useQueryClient();
  const saved = useQuery({ queryKey: workspaceKeys.savedSearches, queryFn: workspaceApi.listSavedSearches });
  const [selected, setSelected] = useState<string | null>(null);
  const [openedFrom, setOpenedFrom] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState<SavedSearch | null>(null);
  const current = saved.data?.find((item) => item.id === selected) ?? saved.data?.[0] ?? null;
  const alerts = useQuery({
    queryKey: workspaceKeys.alerts(current?.id ?? "none"),
    queryFn: () => workspaceApi.savedSearchAlerts(current!.id),
    enabled: current !== null,
  });
  const selectedJob = useAppUiStore((state) => state.selectedId);
  const selectJob = useAppUiStore((state) => state.selectJob);
  const runSearch = useAppUiStore((state) => state.runSearch);

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["workspace"] });
  };
  const markRead = useMutation({
    mutationFn: (id?: string) => workspaceApi.markAlertsRead(id),
    onSuccess: (unread) => {
      queryClient.setQueryData(workspaceKeys.unread, unread);
      invalidate();
    },
    onError: () => toast(t("actionFailed"), { tone: "bad" }),
  });
  const check = useMutation({
    mutationFn: workspaceApi.checkSavedSearches,
    onSuccess: (count) => {
      toast(count > 0 ? tf("alertsFound", { count }) : t("alertsNoneNew"), { tone: count > 0 ? "good" : "neutral" });
      invalidate();
    },
    onError: () => toast(t("actionFailed"), { tone: "bad" }),
  });
  const toggleNotify = useMutation({
    mutationFn: (item: SavedSearch) =>
      workspaceApi.saveSavedSearch({ id: item.id, name: item.name, query: item.query, notify: !item.notify }),
    onSuccess: invalidate,
    onError: () => toast(t("savedSearchFailed"), { tone: "bad" }),
  });
  const remove = useMutation({
    mutationFn: (id: string) => workspaceApi.deleteSavedSearch(id),
    onSuccess: (_, deletedId) => {
      if (useAppUiStore.getState().activeSearchId === deletedId) useAppUiStore.setState({ activeSearchId: null });
      setSelected(null);
      setOpenedFrom(null);
      setConfirmDelete(null);
      invalidate();
      toast(t("savedSearchDeleted"));
    },
    onError: () => toast(t("actionFailed"), { tone: "bad" }),
  });

  const items = alerts.data ?? [];
  // A job highlighted by Search must not open over the inbox on entry.
  const jobInList = current?.id === openedFrom && items.some((job) => job.id === selectedJob);

  return (
    <section aria-label={t("navInbox")} className="screen inbox-screen">
      <header className="screen-header">
        <Bell size={18} aria-hidden />
        <h1 className="screen-title">{t("navInbox")}</h1>
        <span className="screen-subtitle">{t("inboxSubtitle")}</span>
        <div className="screen-actions">
          <Button title={jobText("localCheck")} disabled={check.isPending || !saved.data?.some((item) => item.notify)} onClick={() => check.mutate()} size="sm">
            <RefreshCw aria-hidden="true" />
            {t("alertsCheckNow")}
          </Button>
          <Button
            disabled={markRead.isPending || !saved.data?.some((item) => item.unread > 0)}
            onClick={() => markRead.mutate(undefined)}
            size="sm"
          >
            <CheckCheck aria-hidden="true" />
            {t("alertsMarkAllRead")}
          </Button>
        </div>
      </header>
      {saved.isPending ? (
        <div className="grid gap-2 p-6">
          <span className="skeleton h-10" />
        </div>
      ) : saved.isError ? (
        <div className="screen-pad">
          <ResourceState queries={[saved]} />
        </div>
      ) : !saved.data?.length ? (
        <EmptyState
          actions={
            <Button onClick={() => runSearch(createSearchDraft())} variant="primary">
              <Search aria-hidden="true" />
              {t("inboxGoSearch")}
            </Button>
          }
          icon={<Bell aria-hidden="true" />}
          title={t("inboxEmpty")}
        >
          {t("inboxEmptyHint")}
        </EmptyState>
      ) : (
        <div className="jobs-layout">
          <nav aria-label={t("savedSearches")} className="inbox-list">
            {saved.data.map((item) => (
              <button
                aria-current={current?.id === item.id ? "page" : undefined}
                className="nav-item"
                key={item.id}
                onClick={() => {
                  setSelected(item.id);
                  setOpenedFrom(null);
                }}
                type="button"
              >
                {item.notify ? (
                  <Bell aria-hidden="true" className="mt-0.5" />
                ) : (
                  <BellOff aria-hidden="true" className="mt-0.5" />
                )}
                <span className="grid min-w-0 flex-1 gap-0.5">
                  <span className="nav-label" title={item.name}>{item.name}</span>
                  {item.lastCheckedAt && (
                    <span className="inbox-time truncate">
                      {tf("alertsCheckedAgo", { when: formatRelative(item.lastCheckedAt) ?? "" })}
                    </span>
                  )}
                </span>
                {item.unread ? <span className="nav-unread">{item.unread}</span> : null}
              </button>
            ))}
          </nav>
          {current ? (
            <div className="jobs-main" key={current.id} data-handoff={selected !== null}>
              <div className="inbox-summary">
                <h2>{current.name}</h2>
                <div className="chips">
                  {getActiveFilterChips(draftFor(current)).map((chip) => (
                    <span className="chip" key={chip.id}>
                      <span>{chip.label}</span>
                    </span>
                  ))}
                  {current.query.text ? (
                    <span className="chip">
                      <span>“{current.query.text}”</span>
                    </span>
                  ) : null}
                </div>
                <span className="inbox-actions">
                  <Button onClick={() => runSearch(draftFor(current), current.id)} size="sm">
                    {t("openInSearch")}
                  </Button>
                  <Button
                    disabled={toggleNotify.isPending}
                    onClick={() => toggleNotify.mutate(current)}
                    size="sm"
                    title={t("savedSearchNotifyHint")}
                    variant="ghost"
                  >
                    {current.notify ? <Bell aria-hidden="true" /> : <BellOff aria-hidden="true" />}
                    {current.notify ? t("notificationsOff") : t("notificationsOn")}
                  </Button>
                  {current.unread > 0 ? (
                    <Button disabled={markRead.isPending} onClick={() => markRead.mutate(current.id)} size="sm" variant="ghost">
                      {t("alertsMarkAllRead")}
                    </Button>
                  ) : null}
                  <Button
                    aria-label={t("delete")}
                    icon
                    onClick={() => setConfirmDelete(current)}
                    size="sm"
                    variant="ghost"
                  >
                    <Trash2 aria-hidden="true" />
                  </Button>
                </span>
              </div>
              {items.length >= 200 && <p className="results-meta">{jobText("alertsCap")}</p>}
              <div className="feed" data-profile="false">
                {alerts.isPending ? (
                  <div className="grid gap-2 p-5">
                    <span className="skeleton h-12" />
                  </div>
                ) : alerts.isError ? (
                  <div className="screen-pad">
                    <ResourceState queries={[alerts]} />
                  </div>
                ) : items.length === 0 ? (
                  <EmptyState title={t("alertsEmpty")}>{t("alertsEmptyHint")}</EmptyState>
                ) : (
                  <div aria-label={t("alertsList")} role="list">
                    {items.map((job, index) => (
                      <JobRow
                        compared={false}
                        index={index}
                        job={job}
                        key={job.id}
                        matchProps={{ breakdown: undefined, hasProfile: false }}
                        onSelect={() => {
                          setOpenedFrom(current.id);
                          selectJob(job.id);
                        }}
                        selected={jobInList && selectedJob === job.id}
                        tabIndex={0}
                        total={items.length}
                      />
                    ))}
                  </div>
                )}
              </div>
            </div>
          ) : null}
          {jobInList ? (
            <JobDetail
              active
              jobId={selectedJob}
              key={selectedJob}
              onClose={() => {
                setOpenedFrom(null);
                selectJob(null);
              }}
            />
          ) : null}
        </div>
      )}
      <Dialog
        open={confirmDelete !== null}
        title={t("delete") + "?"}
        onClose={() => setConfirmDelete(null)}
        footer={
          <>
            <Button onClick={() => setConfirmDelete(null)} disabled={remove.isPending}>{t("cancel")}</Button>
            <Button
              variant="danger"
              disabled={remove.isPending}
              onClick={() => confirmDelete && remove.mutate(confirmDelete.id)}
            >
              {t("delete")}
            </Button>
          </>
        }
      >
        {t("savedSearchActive")}: <strong>{confirmDelete?.name}</strong>
      </Dialog>
    </section>
  );
}
