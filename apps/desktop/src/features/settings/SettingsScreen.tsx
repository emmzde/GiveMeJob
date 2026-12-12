import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Bell, Check, ChevronRight, Database, Download, FolderOpen, Info, Keyboard, RefreshCw, Settings2, Wand2 } from "lucide-react";
import { useState, type ReactNode } from "react";
import { useAppUiStore, type SettingsSection, type AppTheme } from "@/app/store/appUiStore";
import { toast } from "@/app/store/toastStore";
import { Button } from "@/components/ui/button";
import { Kbd, Segmented, Switch } from "@/components/ui/controls";
import { Dialog } from "@/components/ui/dialog";
import { ResourceState } from "@/components/ui/resource";
import { EmmyProviderSettings } from "@/features/emmy/EmmyProviderSettings";
import { Sources } from "@/features/settings/Sources";
import { useAppSettings, useSaveSettings } from "@/features/sync/hooks";
import { formatBytes, formatDateTime } from "@/lib/format";
import { t, type AppLocale } from "@/lib/i18n";
import { openSupportLink } from "@/lib/support";
import { systemApi as api, systemKeys, type AppSettings, type BackupFile } from "@/lib/system";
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
      <div className="theme-picker" role="group" aria-label={t("theme")}>
        <h3 className="section-title">{t("theme")}</h3>
        <p className="setting-description">{t("settingsThemeHint")}</p>
        <div className="theme-choices">
          {(["system", "light", "dark"] as AppTheme[]).map((value) => (
            <button key={value} type="button" aria-pressed={ui.theme === value} onClick={() => ui.setTheme(value)}>
              <span className="theme-sample" aria-hidden data-scheme={value}>
                <span />
                <span />
                <span />
              </span>
              <span className="theme-caption">
                {ui.theme === value && <Check size={16} aria-hidden />}
                {t(value === "system" ? "themeSystem" : value === "light" ? "themeLight" : "themeDark")}
              </span>
            </button>
          ))}
        </div>
      </div>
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
      <button className="settings-shortcuts" type="button" onClick={() => ui.setShortcutsOpen(true)} aria-keyshortcuts="?">
        <Keyboard aria-hidden />
        {t("keyboardShortcuts")}
        <span className="ml-auto" aria-hidden><Kbd>?</Kbd></span>
        <ChevronRight aria-hidden />
      </button>
    </>
  );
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
              onClick={() => selected && restore.mutate(selected)}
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
  const current = check.isError || check.isPending || info.isError ? null : info.data;
  return (
    <>
      <ResourceState queries={[info]} />
      <Row
        title={current ? (current.available ? t("updateAvailable") : t("upToDate")) : t("updates")}
        hint={current?.latestVersion ?? undefined}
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
      {current && (
        <>
          <Button onClick={() => action.run(() => api.openReleasePage(current.releaseUrl))}>
            {t("releasePage")}
          </Button>
          <p className="prose whitespace-pre-wrap mt-3">{current.notes}</p>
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
  const [switched, setSwitched] = useState(false);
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
    key: Exclude<keyof AppSettings, "onboardingCompleted" | "syncIntervalHours" | "syncIntervalMinutes">,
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
        return <Sources settings={data} saving={save.isPending} onSave={save.mutate} />;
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
        <Settings2 size={18} aria-hidden />
        <h1 className="screen-title">{t("navSettings")}</h1>
      </header>
      <div className="settings-layout">
        <nav className="settings-nav" aria-label={t("navSettings")}>
          {options.map(([id, Icon, label]) => (
            <button
              key={id}
              className="nav-item"
              aria-current={id === section ? "page" : undefined}
              onClick={() => {
                if (id !== section) setSwitched(true);
                open(id);
              }}
            >
              <Icon aria-hidden />
              {label}
            </button>
          ))}
        </nav>
        <div className="settings-main" key={section} data-handoff={switched}>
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
