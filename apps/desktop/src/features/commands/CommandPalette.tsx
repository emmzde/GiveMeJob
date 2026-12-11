import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Command } from "cmdk";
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
  KanbanSquare,
} from "lucide-react";
import { useState } from "react";
import { createPortal } from "react-dom";

import { useAppUiStore } from "@/app/store/appUiStore";
import type { AppScreen, AppTheme } from "@/app/store/appUiStore";
import { toast } from "@/app/store/toastStore";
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

export function CommandPalette() {
  const open = useAppUiStore((state) => state.commandPaletteOpen);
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
  const applications = useQuery({
    queryKey: workspaceKeys.applications,
    queryFn: () => workspaceApi.listApplications(true),
    enabled: open,
  });
  const savedSearches = useQuery({
    queryKey: workspaceKeys.savedSearches,
    queryFn: workspaceApi.listSavedSearches,
    enabled: open,
  });

  if (!open) return null;

  function close(): void {
    setOpen(false);
    setQuery("");
  }

  function run(action: () => void | Promise<unknown>): void {
    close();
    void Promise.resolve(action()).catch(() => toast(t("actionFailed"), { tone: "bad" }));
  }

  const trimmed = query.trim();

  return createPortal(
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t("commandPalette")}
      className="dialog-backdrop"
      onMouseDown={(event) => event.target === event.currentTarget && close()}
    >
      <Command
        aria-label={t("commandPalette")}
        className="dialog palette"
        label={t("commandPalette")}
        loop
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.preventDefault();
            close();
          }
        }}
      >
        <Command.Input autoFocus onValueChange={setQuery} placeholder={t("commandSearch")} value={query} />
        <Command.List>
          <Command.Empty>{t("commandEmpty")}</Command.Empty>
          {trimmed ? (
            <Command.Group heading={t("commandSearchJobs")}>
              <Command.Item
                onSelect={() => run(() => runSearch(createSearchDraft({ text: trimmed })))}
                value={`search-jobs ${trimmed}`}
              >
                <Search aria-hidden="true" />
                {tf("commandSearchFor", { query: trimmed })}
              </Command.Item>
            </Command.Group>
          ) : null}
          <Command.Group heading={t("commandGo")}>
            {screens.map((item) => (
              <Command.Item
                key={item.screen}
                onSelect={() => run(() => setScreen(item.screen))}
                value={`go ${t(item.label)}`}
              >
                <item.icon aria-hidden="true" />
                {t(item.label)}
                <span className="meta">{item.shortcut}</span>
              </Command.Item>
            ))}
          </Command.Group>
          <Command.Group heading={t("commandActions")}>
            <Command.Item onSelect={() => run(() => setEmmyOpen(true))} value="emmy ask">
              <Sparkles aria-hidden="true" />
              {t("openEmmy")}
              <span className="meta">Ctrl E</span>
            </Command.Item>
            <Command.Item
              onSelect={() =>
                run(async () => {
                  const status = await systemApi.syncStart();
                  queryClient.setQueryData(systemKeys.syncStatus, status);
                })
              }
              value="sync update jobs"
            >
              <RefreshCw aria-hidden="true" />
              {t("syncNow")}
            </Command.Item>
            <Command.Item
              onSelect={() =>
                run(() => useAppUiStore.setState({ screen: "board", newApplicationOpen: true, applicationId: null }))
              }
              value="new application add"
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
              value="import resume cv"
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
              value="backup export"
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
                value={`theme ${t(item.label)}`}
              >
                <item.icon aria-hidden="true" />
                {`${t("theme")}: ${t(item.label)}`}
              </Command.Item>
            ))}
            <Command.Item onSelect={() => run(() => setShortcutsOpen(true))} value="keyboard shortcuts hotkeys">
              <Keyboard aria-hidden="true" />
              {t("keyboardShortcuts")}
              <span className="meta">?</span>
            </Command.Item>
          </Command.Group>
          {savedSearches.data?.length ? (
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
                  value={`saved ${saved.name}`}
                >
                  <Sparkles aria-hidden="true" />
                  {saved.name}
                </Command.Item>
              ))}
            </Command.Group>
          ) : null}
          {applications.data?.length ? (
            <Command.Group heading={t("navBoard")}>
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
                    value={`application ${application.title} ${application.company}`}
                  >
                    <BriefcaseBusiness aria-hidden="true" />
                    <span className="truncate">{application.title}</span>
                    <span className="meta">{application.company}</span>
                  </Command.Item>
                ))}
            </Command.Group>
          ) : null}
        </Command.List>
      </Command>
    </div>,
    document.body,
  );
}
