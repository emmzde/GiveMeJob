import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Building2, ChevronRight, Plus, RefreshCw, Search, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";

import { toast } from "@/app/store/toastStore";
import { SourceCredit } from "@/components/SourceCredit";
import { Button } from "@/components/ui/button";
import { Progress, Switch } from "@/components/ui/controls";
import { ResourceState } from "@/components/ui/resource";
import { syncSummary, useStartSync, useSyncStatus } from "@/features/sync/hooks";
import { jobText } from "@/features/sync/presentation";
import { formatDateTime as date, formatNumber as n } from "@/lib/format";
import { t, tf } from "@/lib/i18n";
import { systemApi as api, systemKeys, SYNC_INTERVALS, SYNC_MINUTE_INTERVALS, type AppSettings, type JobSource, type SyncStatus } from "@/lib/system";
import { SourceDialog, type SourcePrompt } from "./SourceDialog";
import { provider, sourceError, sourceGroup, sourceReadyAt, sourceState, sourceText as s } from "./sourcePresentation";
import "./sources.css";

const separator = " · ";

function changes(added: number, updated: number | undefined, closed: number) {
  return [
    t("addedJobs") + " " + n(added),
    updated !== undefined && jobText("updates") + " " + n(updated),
    t("closedJobs") + " " + n(closed),
  ].filter(Boolean).join(separator);
}

function RunSummary({ status }: { status: SyncStatus }) {
  const { progress, lastRun, running } = status;
  if (running) return (
    <div role="status">
      <strong>{progress ? tf("syncingProgress", { done: progress.done, total: progress.total }) : t("syncing")}</strong>
      {progress?.current && <span> · {progress.current}</span>}
      <Progress label={t("syncing")} value={progress?.total ? Math.round(progress.done / progress.total * 100) : null} />
    </div>
  );
  const summary = syncSummary(status);
  const run = status.error ? null : lastRun;
  return (
    <div role="status">
      <strong className={summary.tone === "bad" ? "source-error" : undefined}>{summary.title}</strong>
      {run && <span> · {date(run.finishedAt ?? run.startedAt)}</span>}
      {run && <p>{changes(run.added, run.updated, run.closed)} · {t("failedSources")} {n(run.sourcesFailed)}</p>}
    </div>
  );
}

// Polling a provider to see whether it can be polled is wasteful. Wake this
// screen only when the next local cooldown expires or the window regains focus.
function useAvailability(sources: JobSource[]) {
  const [now, setNow] = useState(Date.now);
  const waiting = sources.map((source) => sourceReadyAt(source, now));
  const earliest = Math.min(...waiting.map((when) => when ? Date.parse(when) : Infinity));
  useEffect(() => {
    const tick = () => setNow(Date.now());
    const timer = Number.isFinite(earliest)
      ? window.setTimeout(tick, Math.min(2_147_483_647, Math.max(1, earliest - Date.now()))) : undefined;
    window.addEventListener("focus", tick);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("focus", tick);
    };
  }, [earliest]);
  return now;
}

function SourceRow({ source, busy, readyAt, onToggle, onSync, onRemove }: {
  source: JobSource;
  busy: boolean;
  readyAt: string | null;
  onToggle(enabled: boolean): void;
  onSync(): void;
  onRemove(): void;
}) {
  const [open, setOpen] = useState(false);
  const state = sourceState(source);
  const feed = provider(source.kind);
  const refresh = s("refresh") + " " + source.label;
  const hint = feed ? s(feed) : [source.kind, source.board].filter(Boolean).join(" / ");
  const confirmed = source.activeJobs ?? source.openJobs;
  const lastBatch = source.lastSuccessAt && [
    date(source.lastSuccessAt),
    source.lastFetched != null && s("lastBatch") + ": " + n(source.lastFetched),
    source.coverage && s(source.coverage),
  ].filter(Boolean).join(separator);
  const availability = readyAt && s("ready") + " " + date(readyAt);

  return (
    <article className="source-row" aria-label={source.label}>
      <div className="source-main">
        <div className="source-name">
          <button type="button" className="source-expand" aria-expanded={open}
            aria-label={s("details") + " · " + source.label} onClick={() => setOpen(!open)}>
            <ChevronRight size={16} aria-hidden />
          </button>
          {feed ? <SourceCredit source={feed} /> : <strong>{source.label}</strong>}
        </div>
        <span className="source-state" data-state={state}>
          {s(state)}
        </span>
        <div className="source-actions">
          {source.origin === "user" && (
            <Button icon size="sm" variant="ghost" disabled={busy}
              aria-label={t("delete") + " " + source.label} onClick={onRemove}>
              <Trash2 aria-hidden />
            </Button>
          )}
          {source.nextEligibleAt !== undefined && (
            <Button size="sm" variant="ghost" icon disabled={busy || !source.enabled || !!readyAt}
              title={availability || refresh} aria-label={refresh} onClick={onSync}>
              <RefreshCw aria-hidden />
            </Button>
          )}
          <Switch label={source.label} checked={source.enabled} disabled={busy} onChange={onToggle} />
        </div>
      </div>
      <div className="source-info">
        <p>{hint}</p>
        {source.lastError && (
          <p className="source-error">
            {source.lastAttemptAt && <>{jobText("attempt")}: {date(source.lastAttemptAt)} · </>}
            {sourceError(source.lastError)}
          </p>
        )}
        {state === "incomplete" && <p>{jobText("attempt")}: {date(source.lastAttemptAt)}</p>}
        {lastBatch && <p>{(!!source.lastError || state === "incomplete") && t("lastSyncHint") + ": "}{lastBatch}</p>}
        {(source.lastSuccessAt || confirmed > 0 || !!source.staleJobs) && (
          <p>{s("active")}: {n(confirmed)}
            {source.staleJobs !== undefined && <> · {s("stale")}: {n(source.staleJobs)}</>}
          </p>
        )}
        {availability && source.enabled && <p className="source-ready">{availability}</p>}
        {open && (
          <div className="source-details">
            {source.lastSuccessAt && <p>{changes(source.lastAdded, source.lastUpdated, source.lastClosed)}</p>}
            <p>{feed ? s(`${feed}Credit`) : s("rights")}</p>
          </div>
        )}
      </div>
    </article>
  );
}

export function Sources({ settings, saving, onSave }: {
  settings?: AppSettings;
  saving: boolean;
  onSave(next: AppSettings): void;
}) {
  const client = useQueryClient();
  const list = useQuery({ queryKey: systemKeys.sources, queryFn: api.listSources });
  const status = useSyncStatus();
  const sync = useStartSync();
  const cancel = useMutation({
    mutationFn: api.syncCancel,
    onError: () => toast(t("actionFailed"), { tone: "bad" }),
  });
  const toggle = useMutation({
    mutationFn: ({ ids, enabled }: { ids: string[]; enabled: boolean }) => api.setSourcesEnabled(ids, enabled),
    onSuccess: (sources) => {
      client.setQueryData(systemKeys.sources, sources);
      void client.invalidateQueries({ queryKey: systemKeys.syncStatus });
    },
    onError: () => toast(t("settingsSaveFailed"), { tone: "bad" }),
  });
  const [filter, setFilter] = useState("");
  const [prompt, ask] = useState<SourcePrompt | null>(null);
  const all = list.data ?? [];
  const term = filter.trim().toLowerCase();
  const selected = all.filter((item) => item.enabled);
  const now = useAvailability(selected);
  const eligible = selected.filter((item) => !sourceReadyAt(item, now));
  const running = !!status.data?.running;
  const busy = running || sync.isPending || toggle.isPending || saving || !settings ||
    !status.isSuccess || !list.isSuccess;
  const filtered = all.filter((source) => [source.label, source.kind, source.id, source.board].join(" ").toLowerCase().includes(term));
  const next = settings?.syncAuto && date(status.data?.nextAutoAt);
  const groups = ["feeds", "boards", "legacy"] as const;
  return (
    <div className="sources-pane">
      <ResourceState queries={[status, list]} />
      {status.data && (
        <div className="source-run">
          <RunSummary status={status.data} />
          {running ? (
            <Button disabled={cancel.isPending} onClick={() => cancel.mutate()}>{t("cancel")}</Button>
          ) : (
            <Button variant="primary" disabled={busy || !eligible.length}
              onClick={() => sync.mutate()} title={t("syncNowHint")}>
              <RefreshCw aria-hidden />
              {t("syncNow")}
            </Button>
          )}
        </div>
      )}
      {settings && (
        <div className="source-schedule-line">
          <Switch label={t("autoSync")} disabled={busy} checked={settings.syncAuto}
            onChange={(value) => onSave({ ...settings, syncAuto: value })} />
          <span>{t("autoSync")}</span>
          {settings.syncAuto && (
            <select className="select" aria-label={t("syncInterval")}
              value={settings.syncIntervalMinutes ?? settings.syncIntervalHours * 60}
              disabled={busy}
              onChange={(event) => {
                const minutes = Number(event.target.value);
                // An older desktop still reads the previous hours setting.
                if (minutes === 15 || minutes === 30) onSave({ ...settings, syncIntervalMinutes: minutes });
                else onSave({ ...settings, syncIntervalHours: minutes / 60, syncIntervalMinutes: null });
              }}>
              {SYNC_MINUTE_INTERVALS.map((minutes) => <option key={minutes} value={minutes}>{minutes} {jobText("minutes")}</option>)}
              {SYNC_INTERVALS.map((hours) => <option key={hours * 60} value={hours * 60}>{hours} {t("hours")}</option>)}
            </select>
          )}
          {next && <span className="source-meta">{jobText("next")}: {next}</span>}
          <p className="source-meta">{jobText("autoConsent")}</p>
          {settings.syncAuto && <p className="source-meta">{jobText("scheduleLimits")}</p>}
        </div>
      )}
      {list.data && !running && !eligible.length && (
        <p className="source-meta source-hint" role="status">{!all.length ? s("empty") : !selected.length ? jobText("noSources") : s("cooldown")}</p>
      )}
      <div className="source-toolbar">
        <label className="input-group">
          <Search aria-hidden />
          <input type="search" aria-label={t("sourceSearch")} placeholder={t("sourceSearch")}
            value={filter} onChange={(event) => setFilter(event.target.value)} />
        </label>
        <Button onClick={() => ask({ type: "add" })} disabled={busy}>
          <Plus aria-hidden />{t("sourceAdd")}
        </Button>
      </div>
      {groups.map((group) => {
        const sources = filtered.filter((source) => sourceGroup(source) === group);
        // Keep the default feed first and avoid jumping rows as switches change.
        if (group === "feeds") sources.sort((a, b) => Number(b.kind === "jobicy") - Number(a.kind === "jobicy"));
        if (!sources.length && (group !== "boards" || term)) return null;
        const enabled = sources.filter((source) => source.enabled).length;
        const allEnabled = enabled === sources.length;
        return (
          <section className="source-group" aria-label={s(group)} key={group}>
            <header>
              <h3>{s(group)}</h3>
              {!!sources.length && <span className="source-meta">{s("count")}: {n(enabled)} / {n(sources.length)}</span>}
              {group === "feeds" && sources.length > 1 && (
                <Button variant="ghost" size="sm" disabled={busy}
                  onClick={() => toggle.mutate({ ids: sources.map((source) => source.id), enabled: !allEnabled })}>
                  {allEnabled ? t("disableAll") : t("enableAll")}
                </Button>
              )}
            </header>
            {group === "boards" && !sources.length && (
              <p className="source-boards-empty"><Building2 size={18} aria-hidden />{s("boardsHint")}</p>
            )}
            {sources.map((source) => (
              <SourceRow key={source.id} source={source} busy={busy}
                readyAt={sourceReadyAt(source, now)}
                onToggle={(enabled) => {
                  if (enabled && group !== "feeds") ask({ type: "enable", source });
                  else toggle.mutate({ ids: [source.id], enabled });
                }}
                onSync={() => sync.mutate(source.id)}
                onRemove={() => ask({ type: "remove", source })} />
            ))}
          </section>
        );
      })}
      {list.data && term && !filtered.length && <p className="muted py-4">{t("suggestionsEmpty")}</p>}
      <p className="source-note">{jobText("scope")}</p>
      {prompt && (
        <SourceDialog prompt={prompt} sources={all} busy={busy} onClose={(added) => {
          if (added) setFilter("");
          ask(null);
        }} />
      )}
    </div>
  );
}
