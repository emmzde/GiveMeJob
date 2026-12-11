import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Bell, Database, Download, FolderOpen, Info, RefreshCw, Settings2, Trash2, Wand2 } from "lucide-react";
import { useState, type ReactNode } from "react";
import { useAppUiStore, type SettingsSection, type AppTheme } from "@/app/store/appUiStore";
import { toast } from "@/app/store/toastStore";
import { Button } from "@/components/ui/button";
import { Segmented, Switch, Progress } from "@/components/ui/controls";
import { Dialog } from "@/components/ui/dialog";
import { ResourceState } from "@/components/ui/resource";
import { EmmyProviderSettings } from "@/features/emmy/EmmyProviderSettings";
import { useAppSettings, useSaveSettings, useSyncStatus, useStartSync } from "@/features/sync/hooks";
import { formatNumber, formatBytes, formatDateTime, formatRelative } from "@/lib/format";
import { t, type AppLocale } from "@/lib/i18n";
import { openSupportLink } from "@/lib/support";
import { systemApi as api, systemKeys, SYNC_INTERVALS, type AppSettings, type BackupFile } from "@/lib/system";
import { useAction } from "@/lib/useAction";

function Row({ title, hint, children }: { title: string; hint?: string; children: ReactNode }) {
  return (
    <div className="setting-row">
      <div className="setting-text">
        <p className="setting-title">{title}</p>
        {hint && <p className="setting-description">{hint}</p>}
      </div>
      {children}
    </div>
  );
}

function General() {
  const ui = useAppUiStore();
  return (
    <>
      <Row title={t("theme")} hint={t("settingsThemeHint")}>
        <Segmented<AppTheme>
          label={t("theme")}
          value={ui.theme}
          options={[
            { value: "system", label: t("themeSystem") },
            { value: "light", label: t("themeLight") },
            { value: "dark", label: t("themeDark") },
          ]}
          onChange={ui.setTheme}
        />
      </Row>
      <Row title={t("language")} hint={t("languageDescription")}>
        <Segmented<AppLocale>
          label={t("language")}
          value={ui.language}
          options={[
            { value: "ru", label: "Русский" },
            { value: "en", label: "English" },
          ]}
          onChange={ui.setLanguage}
        />
      </Row>
      <Row title={t("keyboardShortcuts")}>
        <Button onClick={() => ui.setShortcutsOpen(true)}>{t("keyboardShortcuts")}</Button>
      </Row>
    </>
  );
}

function Sources() {
  const list = useQuery({ queryKey: systemKeys.sources, queryFn: api.listSources });
  const status = useSyncStatus();
  const sync = useStartSync();
  const action = useAction("system");
  const [filter, setFilter] = useState("");
  const filtered = (list.data ?? []).filter((s) =>
    (s.label + " " + s.kind + " " + s.id).toLowerCase().includes(filter.toLowerCase()),
  );
  const enabled = filtered.filter((s) => s.enabled).length;
  const p = status.data?.progress;
  const run = status.data?.lastRun;
  const busy = action.busy || status.data?.running;
  return (
    <>
      <ResourceState queries={[status, list]} />
      <Row
        title={status.data?.running ? t("syncing") : (formatDateTime(status.data?.lastSuccessAt) ?? t("syncNever"))}
        hint={run ? tfRun(run.added, run.closed, run.sourcesFailed) : undefined}
      >
        {status.data?.running ? (
          <Button onClick={() => action.run(api.syncCancel)}>{t("cancel")}</Button>
        ) : (
          <Button
            variant="primary"
            disabled={!list.data?.some((s) => s.enabled) || sync.isPending}
            onClick={() => sync.mutate()}
          >
            <RefreshCw />
            {t("syncNow")}
          </Button>
        )}
      </Row>
      {status.data?.running && (
        <div role="status">
          {p?.current} {p?.done} / {p?.total}
          <Progress label={t("syncing")} value={p?.total ? Math.round((p.done / p.total) * 100) : null} />
        </div>
      )}
      <p className="callout">{t("syncExplanation")}</p>
      <form
        className="flex gap-2 my-4"
        onSubmit={(event) => {
          event.preventDefault();
          const form = event.currentTarget;
          const url = String(new FormData(form).get("url"));
          action.run(
            () => api.addSource(url.trim()),
            () => form.reset(),
          );
        }}
      >
        <input
          type="url"
          required
          className="input flex-1"
          name="url"
          aria-label={t("sourceUrl")}
          placeholder={t("sourceUrl")}
        />
        <Button type="submit" disabled={busy}>
          {t("sourceAdd")}
        </Button>
      </form>
      <div className="flex items-center gap-3">
        <input
          className="input flex-1"
          type="search"
          placeholder={t("sourceSearch")}
          aria-label={t("sourceSearch")}
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
        />
        <span className="muted tabular">
          {enabled} / {filtered.length}
        </span>
        <Button
          disabled={!filtered.length || busy}
          onClick={() =>
            action.run(() =>
              api.setSourcesEnabled(
                filtered.map((s) => s.id),
                enabled !== filtered.length,
              ),
            )
          }
        >
          {enabled === filtered.length ? t("disableAll") : t("enableAll")}
        </Button>
      </div>
      {filtered.map((s) => (
        <Row
          key={s.id}
          title={s.label}
          hint={[
            s.kind,
            formatNumber(s.openJobs) + " " + t("vacancyMany"),
            formatRelative(s.lastSuccessAt) ?? t("syncNever"),
          ].join(" · ")}
        >
          {s.lastError && <span className="badge badge-bad">{s.lastError}</span>}
          {s.origin === "user" && (
            <Button
              icon
              size="sm"
              variant="ghost"
              disabled={busy}
              aria-label={t("delete") + " " + s.label}
              onClick={() => action.run(() => api.removeSource(s.id))}
            >
              <Trash2 />
            </Button>
          )}
          <Switch
            label={s.label}
            checked={s.enabled}
            disabled={busy}
            onChange={(v) => action.run(() => api.setSourcesEnabled([s.id], v))}
          />
        </Row>
      ))}
      {list.data && !filtered.length && <p className="muted py-4">{t("suggestionsEmpty")}</p>}
    </>
  );
}

function tfRun(added: number, closed: number, failed: number) {
  return [t("addedJobs") + " " + added, t("closedJobs") + " " + closed, t("failedSources") + " " + failed].join(" · ");
}

function Data() {
  const info = useQuery({ queryKey: systemKeys.appInfo, queryFn: api.appInfo, staleTime: 0 });
  const backups = useQuery({ queryKey: systemKeys.backups, queryFn: api.listBackups, staleTime: 0 });
  const [selected, select] = useState<BackupFile | null>(null);
  const action = useAction("system");
  const cache = useQueryClient();
  const restore = useMutation({
    mutationFn: api.restoreBackup,
    onSuccess: async () => {
      select(null);
      useAppUiStore.setState({
        selectedId: null,
        compareIds: [],
        applicationId: null,
        emmyOpen: false,
        pendingSearch: null,
      });
      // Keep the onboarding gate mounted while refreshing restored settings.
      await cache.resetQueries({ predicate: (q) => q.queryKey[0] !== "system" && q.queryKey[0] !== "catalog" });
      await cache.invalidateQueries({ queryKey: ["system"] });
      toast(t("backupRestored"), { tone: "good" });
    },
    onError: () => toast(t("restoreFailed"), { tone: "bad" }),
  });
  return (
    <>
      <ResourceState queries={[info, backups]} />
      <Row title={t("backups")} hint={t("backupHint")}>
        <Button
          disabled={action.busy}
          onClick={() =>
            action.run(async () => {
              const file = await api.createBackup();
              if (file) toast(t("backupCreated"), { detail: file.path, tone: "good" });
            })
          }
        >
          {t("createBackup")}
        </Button>
        <Button disabled={action.busy} onClick={() => action.run(async () => select(await api.pickBackup()))}>
          {t("openBackup")}
        </Button>
      </Row>
      {backups.data?.map((b) => (
        <Row key={b.path} title={b.fileName} hint={formatDateTime(b.manifest.createdAt) + " · " + formatBytes(b.bytes)}>
          <Button
            icon
            size="sm"
            aria-label={t("openFolder")}
            onClick={() => action.run(() => api.revealBackup(b.path))}
          >
            <FolderOpen />
          </Button>
          <Button size="sm" onClick={() => select(b)}>
            {t("backupRestore")}
          </Button>
        </Row>
      ))}
      <Row title={t("exportData")} hint={t("exportHint")}>
        {(["json", "csv"] as const).map((format) => (
          <Button
            key={format}
            disabled={action.busy}
            onClick={() =>
              action.run(async () => {
                const path = await api.exportData(format);
                if (path) toast(t("exported"), { detail: path, tone: "good" });
              })
            }
          >
            <Download />
            {format.toUpperCase()}
          </Button>
        ))}
      </Row>
      {info.data && (
        <>
          <Row title={t("localCatalog")}>
            <span>{formatBytes(info.data.libraryBytes)}</span>
          </Row>
          <Row title={t("userData")} hint={info.data.dataDir ?? ""}>
            {formatBytes(info.data.userDbBytes)}
            <Button onClick={() => action.run(api.openDataFolder)}>{t("openFolder")}</Button>
          </Row>
        </>
      )}
      <Dialog
        open={!!selected}
        title={t("restoreTitle")}
        onClose={() => {
          if (!restore.isPending) select(null);
        }}
        footer={
          <>
            <Button disabled={restore.isPending} onClick={() => select(null)}>
              {t("cancel")}
            </Button>
            <Button
              disabled={restore.isPending}
              variant="danger"
              onClick={() => selected && restore.mutate(selected.path)}
            >
              {t("backupRestore")}
            </Button>
          </>
        }
      >
        <p>{t("restoreWarning")}</p>
        {selected && (
          <p className="muted my-3">
            {selected.fileName} · {formatDateTime(selected.manifest.createdAt)} · {t("navBoard")}{" "}
            {selected.manifest.applications} · {t("savedSearches")} {selected.manifest.savedSearches}
          </p>
        )}
      </Dialog>
    </>
  );
}

function Updates() {
  const info = useQuery({ queryKey: systemKeys.update, queryFn: api.lastUpdateInfo });
  const cache = useQueryClient();
  const action = useAction();
  const check = useMutation({
    mutationFn: api.checkForUpdates,
    onSuccess: (result) => cache.setQueryData(systemKeys.update, result),
  });
  return (
    <>
      <ResourceState queries={[info]} />
      <Row
        title={info.data ? (info.data.available ? t("updateAvailable") : t("upToDate")) : t("updates")}
        hint={info.data?.latestVersion ?? undefined}
      >
        <Button disabled={check.isPending} onClick={() => check.mutate()}>
          {check.isPending ? t("loading") : t("checkUpdates")}
        </Button>
      </Row>
      {check.isError && (
        <p role="alert" className="field-error">
          {t("updateError")}
        </p>
      )}
      {info.data && (
        <>
          <Button onClick={() => action.run(() => api.openReleasePage(info.data!.releaseUrl))}>
            {t("releasePage")}
          </Button>
          <p className="prose whitespace-pre-wrap mt-3">{info.data.notes}</p>
        </>
      )}
    </>
  );
}

function About() {
  const info = useQuery({ queryKey: systemKeys.appInfo, queryFn: api.appInfo });
  const action = useAction();
  return (
    <>
      <ResourceState queries={[info]} />
      <Row title={"GiveMeJob! " + (info.data?.version ?? "")} hint={t("resumePrivacy")}>
        <Button onClick={() => action.run(() => openSupportLink("github"))}>GitHub</Button>
        <Button onClick={() => action.run(() => openSupportLink("feedback"))}>{t("feedback")}</Button>
      </Row>
    </>
  );
}

export function SettingsScreen() {
  const section = useAppUiStore((s) => s.settingsSection);
  const open = useAppUiStore((s) => s.openSettings);
  const settings = useAppSettings();
  const save = useSaveSettings();
  const options = [
    ["general", Settings2, t("general")],
    ["sources", RefreshCw, t("syncSources")],
    ["emmy", Wand2, "Emmy AI"],
    ["notifications", Bell, t("notifications")],
    ["data", Database, t("data")],
    ["updates", Download, t("updates")],
    ["about", Info, t("about")],
  ] as const;
  const data = settings.data;
  function toggle(
    key: Exclude<keyof AppSettings, "onboardingCompleted" | "syncIntervalHours">,
    title: string,
    hint: string,
  ) {
    return (
      data && (
        <Row title={title} hint={hint}>
          <Switch
            label={title}
            disabled={save.isPending}
            checked={data[key]}
            onChange={(v) => save.mutate({ ...data, [key]: v })}
          />
        </Row>
      )
    );
  }
  function render(key: SettingsSection) {
    switch (key) {
      case "general":
        return <General />;
      case "sources":
        return (
          <>
            {toggle("syncAuto", t("autoSync"), t("consentSync"))}
            {data && (
              <Row title={t("syncInterval")}>
                <select
                  aria-label={t("syncInterval")}
                  className="select"
                  value={data.syncIntervalHours}
                  disabled={save.isPending}
                  onChange={(e) => save.mutate({ ...data, syncIntervalHours: Number(e.target.value) })}
                >
                  {SYNC_INTERVALS.map((n) => (
                    <option key={n} value={n}>
                      {n} {t("hours")}
                    </option>
                  ))}
                </select>
              </Row>
            )}
            <Sources />
          </>
        );
      case "notifications":
        return (
          <>
            {toggle("notifyNewMatches", t("alertsList"), t("savedSearchNotifyHint"))}
            {toggle("notifyReminders", t("reminders"), t("reminderHint"))}
          </>
        );
      case "emmy":
        return <EmmyProviderSettings />;
      case "data":
        return (
          <>
            {toggle("autoBackup", t("autoBackup"), t("backupKeep"))}
            <Data />
          </>
        );
      case "updates":
        return (
          <>
            {toggle("checkUpdates", t("autoUpdate"), t("consentUpdate"))}
            <Updates />
          </>
        );
      case "about":
        return <About />;
    }
  }
  return (
    <section className="screen">
      <header className="screen-header">
        <h1 className="screen-title">{t("navSettings")}</h1>
      </header>
      <div className="settings-layout">
        <nav className="settings-nav" aria-label={t("navSettings")}>
          {options.map(([id, Icon, label]) => (
            <button
              key={id}
              className="nav-item"
              aria-current={id === section ? "page" : undefined}
              onClick={() => open(id)}
            >
              <Icon aria-hidden />
              {label}
            </button>
          ))}
        </nav>
        <div className="settings-main" key={section}>
          <div className="max-w-[840px] mx-auto">
            <h2 className="subheading">{options.find((o) => o[0] === section)?.[2]}</h2>
            <ResourceState queries={[settings]} />
            {render(section)}
          </div>
        </div>
      </div>
    </section>
  );
}
