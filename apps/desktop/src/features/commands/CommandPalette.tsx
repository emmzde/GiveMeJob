import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Command, useCommandState } from "cmdk";
import {
  BarChart3,
  Bell,
  BriefcaseBusiness,
  CalendarDays,
  DatabaseBackup,
  FileUp,
  FileUser,
  Keyboard,
  Languages,
  Monitor,
  Moon,
  Plus,
  RefreshCw,
  Search,
  Settings,
  Sparkles,
  Star,
  Sun,
  Wand2,
  X,
  KanbanSquare,
} from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";

import { useAppUiStore } from "@/app/store/appUiStore";
import type { AppScreen, AppTheme } from "@/app/store/appUiStore";
import { toast } from "@/app/store/toastStore";
import { CompanyAvatar } from "@/components/ui/company-avatar";
import { Kbd } from "@/components/ui/controls";
import { useMotionPresence } from "@/components/ui/useMotionPresence";
import { createSearchQuery, MAX_QUERY_LENGTH, searchLocalJobs } from "@/lib/catalog";
import { normalizeJobTitle } from "@/features/feed/jobPresentation";
import { createSearchDraft } from "@/features/feed/searchDraft";
import { careerApi, careerKeys } from "@/lib/career";
import { t, tf } from "@/lib/i18n";
import type { MessageKey } from "@/lib/i18n";
import { systemApi, systemKeys } from "@/lib/system";
import { workspaceApi, workspaceKeys } from "@/lib/workspace";

const screens: ReadonlyArray<{ screen: AppScreen; label: MessageKey; icon: typeof Search; shortcut: string }> = [
  { screen: "search", label: "navSearch", icon: Search, shortcut: "Ctrl 1" },
  { screen: "foryou", label: "navForYou", icon: Star, shortcut: "Ctrl 2" },
  { screen: "inbox", label: "navInbox", icon: Bell, shortcut: "Ctrl 3" },
  { screen: "board", label: "navBoard", icon: KanbanSquare, shortcut: "Ctrl 4" },
  { screen: "calendar", label: "navCalendar", icon: CalendarDays, shortcut: "Ctrl 5" },
  { screen: "insights", label: "navInsights", icon: BarChart3, shortcut: "Ctrl 6" },
  { screen: "profile", label: "navProfile", icon: FileUser, shortcut: "Ctrl 7" },
  { screen: "studio", label: "navStudio", icon: Wand2, shortcut: "Ctrl 8" },
  { screen: "settings", label: "navSettings", icon: Settings, shortcut: "Ctrl ," },
];

const themes: ReadonlyArray<{ theme: AppTheme; label: MessageKey; icon: typeof Sun }> = [
  { theme: "system", label: "themeSystem", icon: Monitor },
  { theme: "light", label: "themeLight", icon: Sun },
  { theme: "dark", label: "themeDark", icon: Moon },
];

const scopes = [
  { id: "all", label: "commandScopeAll", empty: "commandEmpty" },
  { id: "jobs", label: "commandScopeJobs", empty: "commandJobsHint" },
  { id: "applications", label: "commandScopeApplications", empty: "commandNoApplications" },
  { id: "saved", label: "commandScopeSaved", empty: "commandNoSaved" },
  { id: "actions", label: "commandScopeActions", empty: "commandEmpty" },
] as const;

export function CommandPalette() {
  const open = useAppUiStore((state) => state.commandPaletteOpen);
  const present = useMotionPresence(open ? "palette" : null);
  return present ? <PaletteContent active={open} /> : null;
}

function PaletteContent({ active }: { active: boolean }) {
  const inputRef = useRef<HTMLInputElement>(null);
  const selectJob = useAppUiStore((s) => s.selectJob);
  const setOpen = useAppUiStore((state) => state.setCommandPaletteOpen);
  const setScreen = useAppUiStore((state) => state.setScreen);
  const setTheme = useAppUiStore((state) => state.setTheme);
  const language = useAppUiStore((state) => state.language);
  const setLanguage = useAppUiStore((state) => state.setLanguage);
  const setEmmyOpen = useAppUiStore((state) => state.setEmmyOpen);
  const runSearch = useAppUiStore((state) => state.runSearch);
  const openApplication = useAppUiStore((state) => state.openApplication);
  const setShortcutsOpen = useAppUiStore((state) => state.setShortcutsOpen);
  const queryClient = useQueryClient();
  const [query, setQuery] = useState("");
  const [scopeIndex, setScopeIndex] = useState(0);
  const [scopeChanged, setScopeChanged] = useState(false);
  const scope = scopes[scopeIndex]!;
  const all = scope.id === "all";
  const showJobs = all || scope.id === "jobs";
  const previewLimit = all ? 4 : 12;
  const applications = useQuery({
    queryKey: workspaceKeys.applications,
    queryFn: () => workspaceApi.listApplications(true),
  });
  const savedSearches = useQuery({
    queryKey: workspaceKeys.savedSearches,
    queryFn: workspaceApi.listSavedSearches,
  });

  const trimmed = query.trim();
  const [term, setTerm] = useState("");
  useEffect(() => {
    const timer = window.setTimeout(() => setTerm(trimmed), 130);
    return () => window.clearTimeout(timer);
  }, [trimmed]);
  const preview = useQuery({
    queryKey: ["catalog", "palette", term, previewLimit],
    queryFn: () => searchLocalJobs(createSearchQuery({ text: term, limit: previewLimit })),
    enabled: active && showJobs && term.length >= 2 && term === trimmed,
    staleTime: 30_000,
    retry: false,
  });
  useLayoutEffect(() => {
    if (!active) return;
    const previous = document.activeElement;
    inputRef.current?.focus();
    return () => {
      if (previous instanceof HTMLElement) previous.focus({ preventScroll: true });
    };
  }, [active]);

  // Recreate cmdk's selection on a scope switch, but preserve the search text.
  useLayoutEffect(() => {
    const input = inputRef.current;
    input?.focus({ preventScroll: true });
    input?.closest(".palette")?.querySelector('[aria-pressed="true"]')
      ?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [scopeIndex]);

  function changeScope(index: number): void {
    if (index === scopeIndex) inputRef.current?.focus({ preventScroll: true });
    else {
      setScopeChanged(true);
      setScopeIndex(index);
    }
  }

  function close(): void {
    setOpen(false);
  }

  function run(action: () => void | Promise<unknown>): void {
    close();
    void Promise.resolve(action()).catch(() => toast(t("actionFailed"), { tone: "bad" }));
  }

  return createPortal(
    <div
      role="dialog"
      aria-modal={active || undefined}
      aria-hidden={!active || undefined}
      inert={!active}
      data-exiting={!active}
      data-scoped={scopeChanged}
      aria-label={t("commandPalette")}
      className="dialog-backdrop palette-backdrop"
      onMouseDown={(event) => event.target === event.currentTarget && close()}
    >
      <Command
        key={scope.id}
        aria-label={t("commandPalette")}
        className="dialog palette"
        label={t("commandPalette")}
        loop
        onKeyDown={(event) => {
          if (!active || event.nativeEvent.isComposing) return;
          if (event.key === "Tab") {
            event.preventDefault();
            changeScope((scopeIndex + (event.shiftKey ? -1 : 1) + scopes.length) % scopes.length);
          }
          if (event.key === "Escape") {
            event.preventDefault();
            if (all) close();
            else changeScope(0);
          }
        }}
      >
        <div className="palette-input">
          {preview.isFetching && term === trimmed ? <span className="spinner" /> : <Search aria-hidden />}
          <Command.Input
            ref={inputRef}
            maxLength={MAX_QUERY_LENGTH}
            onValueChange={setQuery}
            placeholder={t("commandSearch")}
            value={query}
          />
          {query && (
            <button
              className="palette-clear"
              aria-label={t("clearSearch")}
              onClick={() => {
                setQuery("");
                inputRef.current?.focus();
              }}
              tabIndex={-1}
              type="button"
            >
              <X aria-hidden="true" />
            </button>
          )}
          <button className="kbd" type="button" aria-label={t(all ? "close" : "commandScopeAll")} tabIndex={-1} onClick={() => all ? close() : changeScope(0)}>
            Esc
          </button>
        </div>
        <div className="palette-scopes" role="group" aria-label={t("commandScopeHint")}>
          {scopes.map((item, index) => (
            <button
              key={item.id}
              aria-pressed={index === scopeIndex}
              onClick={() => changeScope(index)}
              tabIndex={-1}
              type="button"
            >
              {t(item.label)}
            </button>
          ))}
          <span className="palette-scope-key" title={t("commandScopeHint")}><Kbd>Tab</Kbd></span>
        </div>
        <Command.List>
          <Command.Empty>{t(scope.empty)}</Command.Empty>
          {showJobs && trimmed ? (
            <Command.Group heading={t("commandSearchJobs")}>
              <Command.Item
                onSelect={() => run(() => runSearch(createSearchDraft({ text: trimmed })))}
                value={`search-jobs ${trimmed}`}
              >
                <Search aria-hidden="true" />
                <span className="truncate">{tf("commandSearchFor", { query: trimmed })}</span>
              </Command.Item>
              {term === trimmed &&
                term.length >= 2 &&
                preview.data?.items.map((job) => (
                  <Command.Item
                    key={job.id}
                    value={`job ${job.id} ${trimmed}`}
                    keywords={[job.company, job.title, job.locationText]}
                    onSelect={() =>
                      run(() => {
                        runSearch(createSearchDraft({ text: trimmed }));
                        selectJob(job.id);
                      })
                    }
                  >
                    <CompanyAvatar name={job.company} />
                    <span className="truncate">{normalizeJobTitle(job.title)}</span>
                    <span className="meta truncate">{[job.company, job.locationText].filter(Boolean).join(" · ")}</span>
                  </Command.Item>
                ))}
            </Command.Group>
          ) : null}
          {all && (
            <Command.Group heading={t("commandGo")}>
              {screens.map((item) => (
                <Command.Item
                  key={item.screen}
                  onSelect={() => run(() => setScreen(item.screen))}
                  value={`go ${t(item.label)}`}
                  keywords={[item.screen, item.shortcut]}
                >
                  <item.icon aria-hidden="true" />
                  {t(item.label)}
                  <span className="meta">
                    {item.shortcut.split(" ").map((key) => (
                      <Kbd key={key}>{key}</Kbd>
                    ))}
                  </span>
                </Command.Item>
              ))}
            </Command.Group>
          )}
          {(all || scope.id === "actions") && (
            <Command.Group heading={t("commandActions")}>
              <Command.Item onSelect={() => run(() => setEmmyOpen(true))} value={`emmy ask ${t("openEmmy")}`}>
                <Sparkles aria-hidden="true" />
                {t("openEmmy")}
                <span className="meta">
                  <Kbd>Ctrl</Kbd>
                  <Kbd>E</Kbd>
                </span>
              </Command.Item>
              <Command.Item
                onSelect={() =>
                  run(async () => {
                    const status = await systemApi.syncStart();
                    queryClient.setQueryData(systemKeys.syncStatus, status);
                  })
                }
                value={`sync update jobs ${t("syncNow")}`}
              >
                <RefreshCw aria-hidden="true" />
                {t("syncNow")}
              </Command.Item>
              <Command.Item
                onSelect={() =>
                  run(() =>
                    useAppUiStore.setState({
                      screen: "board",
                      emmyExpanded: false,
                      newApplicationOpen: true,
                      applicationId: null,
                    }),
                  )
                }
                value={`new application add ${t("newApplication")}`}
              >
                <Plus aria-hidden="true" />
                {t("newApplication")}
              </Command.Item>
              <Command.Item
                onSelect={() =>
                  run(async () => {
                    const resume = await careerApi.pickResume();
                    if (resume) {
                      queryClient.setQueryData(careerKeys.resume, resume);
                      void queryClient.invalidateQueries({ queryKey: ["career"] });
                      setScreen("profile");
                      toast(t("resumeImported"), { tone: "good", detail: resume.fileName });
                    }
                  })
                }
                value={`import resume cv ${t("importResume")}`}
              >
                <FileUp aria-hidden="true" />
                {t("importResume")}
              </Command.Item>
              <Command.Item
                onSelect={() =>
                  run(async () => {
                    const backup = await systemApi.createBackup();
                    if (backup) toast(t("backupCreated"), { tone: "good", detail: backup.fileName });
                  })
                }
                value={`backup export ${t("createBackup")}`}
              >
                <DatabaseBackup aria-hidden="true" />
                {t("createBackup")}
              </Command.Item>
              <Command.Item
                onSelect={() => run(() => setLanguage(language === "ru" ? "en" : "ru"))}
                value="language язык"
              >
                <Languages aria-hidden="true" />
                {language === "ru" ? "Switch to English" : "Переключить на русский"}
              </Command.Item>
              {themes.map((item) => (
                <Command.Item
                  key={item.theme}
                  onSelect={() => run(() => setTheme(item.theme))}
                  value={`theme ${t("theme")} ${t(item.label)}`}
                >
                  <item.icon aria-hidden="true" />
                  {`${t("theme")}: ${t(item.label)}`}
                </Command.Item>
              ))}
              <Command.Item
                onSelect={() => run(() => setShortcutsOpen(true))}
                value={`keyboard shortcuts hotkeys ${t("keyboardShortcuts")}`}
              >
                <Keyboard aria-hidden="true" />
                {t("keyboardShortcuts")}
                <span className="meta">
                  <Kbd>?</Kbd>
                </span>
              </Command.Item>
            </Command.Group>
          )}
          {(all || scope.id === "saved") && savedSearches.data?.length ? (
            <Command.Group heading={t("savedSearches")}>
              {savedSearches.data.map((saved) => (
                <Command.Item
                  key={saved.id}
                  onSelect={() =>
                    run(() =>
                      runSearch(
                        createSearchDraft({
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
                        }),
                        saved.id,
                      ),
                    )
                  }
                  value={`saved ${saved.id} ${saved.name}`}
                >
                  <Sparkles aria-hidden="true" />
                  {saved.name}
                </Command.Item>
              ))}
            </Command.Group>
          ) : null}
          {(all || scope.id === "applications") && applications.data?.length ? (
            <Command.Group heading={t("commandScopeApplications")}>
              {applications.data
                .filter((a) => !trimmed || (a.title + " " + a.company).toLowerCase().includes(trimmed.toLowerCase()))
                .slice(0, 60)
                .map((application) => (
                  <Command.Item
                    key={application.id}
                    onSelect={() =>
                      run(() => {
                        setScreen("board");
                        openApplication(application.id);
                      })
                    }
                    value={`application ${application.id} ${application.title} ${application.company}`}
                  >
                    <BriefcaseBusiness aria-hidden="true" />
                    <span className="truncate">{application.title}</span>
                    <span className="meta">{application.company}</span>
                  </Command.Item>
                ))}
            </Command.Group>
          ) : null}
        </Command.List>
        {showJobs && preview.isError && term.length >= 2 && term === trimmed && (
          <p role="status" className="palette-error">{t("commandCatalogFailed")}</p>
        )}
        <footer className="palette-footer">
          <span>
            <Kbd>↑</Kbd>
            <Kbd>↓</Kbd>
            {t("commandNavigate")}
          </span>
          <CommandAction />
        </footer>
      </Command>
    </div>,
    document.body,
  );
}

function CommandAction() {
  const selected = useCommandState((state) => state.value);
  const label = selected?.startsWith("job ")
    ? "commandOpenJob"
    : selected?.startsWith("application ")
      ? "commandOpenApplication"
      : selected?.startsWith("go ")
        ? "commandOpenSection"
        : selected?.startsWith("search-jobs ") || selected?.startsWith("saved ")
          ? "commandSearchJobs"
          : "commandRun";
  return selected ? (
    <span>
      {t(label)}
      <Kbd>Enter ↵</Kbd>
    </span>
  ) : null;
}
