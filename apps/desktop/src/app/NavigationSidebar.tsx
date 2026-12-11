import { useQuery } from "@tanstack/react-query";
import {
  BarChart3,
  Bell,
  CalendarDays,
  FileUser,
  KanbanSquare,
  Plus,
  Search,
  Settings,
  Sparkles,
  Star,
  Wand2,
} from "lucide-react";
import type { ReactNode } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import type { AppScreen } from "@/app/store/appUiStore";
import { createSearchDraft } from "@/features/feed/searchDraft";
import { t } from "@/lib/i18n";
import { workspaceApi, workspaceKeys } from "@/lib/workspace";

function NavItem({
  screen,
  icon,
  label,
  shortcut,
  count,
  unread,
  className,
}: {
  screen: AppScreen;
  icon: ReactNode;
  label: string;
  shortcut?: string;
  count?: number;
  unread?: number;
  className?: string;
}) {
  const current = useAppUiStore((state) => state.screen);
  const setScreen = useAppUiStore((state) => state.setScreen);
  return (
    <button
      aria-current={current === screen ? "page" : undefined}
      aria-keyshortcuts={shortcut}
      className={`nav-item ${className ?? ""}`}
      onClick={() => setScreen(screen)}
      title={label}
      type="button"
    >
      {icon}
      <span className="nav-label">{label}</span>
      {unread ? <span className="nav-unread">{unread > 99 ? "99+" : unread}</span> : null}
      {!unread && count ? <span className="nav-count">{count}</span> : null}
    </button>
  );
}

export function NavigationSidebar() {
  const applications = useQuery({
    queryKey: workspaceKeys.applications,
    queryFn: () => workspaceApi.listApplications(true),
  });
  const unread = useQuery({
    queryKey: workspaceKeys.unread,
    queryFn: workspaceApi.unreadAlertCount,
    staleTime: 30_000,
  });
  const savedSearches = useQuery({ queryKey: workspaceKeys.savedSearches, queryFn: workspaceApi.listSavedSearches });
  const runSearch = useAppUiStore((state) => state.runSearch);
  const pendingSearchId = useAppUiStore((state) => state.pendingSearch?.savedSearchId ?? null);
  const activeCount = applications.data?.filter((item) => !item.archived && item.stage !== "rejected").length ?? 0;

  return (
    <nav aria-label={t("mainNavigation")} className="sidebar">
      <div className="nav-group">
        <NavItem icon={<Search aria-hidden="true" />} label={t("navSearch")} screen="search" shortcut="Control+1" />
        <NavItem icon={<Star aria-hidden="true" />} label={t("navForYou")} screen="foryou" shortcut="Control+2" />
        <NavItem
          icon={<Bell aria-hidden="true" />}
          label={t("navInbox")}
          screen="inbox"
          shortcut="Control+3"
          unread={unread.data ?? 0}
        />
      </div>
      <div className="nav-group">
        <NavItem
          count={activeCount}
          icon={<KanbanSquare aria-hidden="true" />}
          label={t("navBoard")}
          screen="board"
          shortcut="Control+4"
        />
        <NavItem
          icon={<CalendarDays aria-hidden="true" />}
          label={t("navCalendar")}
          screen="calendar"
          shortcut="Control+5"
        />
        <NavItem
          icon={<BarChart3 aria-hidden="true" />}
          label={t("navInsights")}
          screen="insights"
          shortcut="Control+6"
        />
      </div>
      <div className="nav-group">
        <NavItem icon={<FileUser aria-hidden="true" />} label={t("navProfile")} screen="profile" shortcut="Control+7" />
        <NavItem
          className="nav-item-emmy"
          icon={<Wand2 aria-hidden="true" />}
          label={t("navStudio")}
          screen="studio"
          shortcut="Control+8"
        />
      </div>
      <div className="nav-group">
        <div className="nav-group-title">
          <span>{t("savedSearches")}</span>
          <button
            aria-label={t("saveCurrentSearch")}
            className="btn btn-ghost btn-sm btn-icon"
            onClick={() => runSearch(createSearchDraft(), null)}
            title={t("savedSearchHowTo")}
            type="button"
          >
            <Plus aria-hidden="true" />
          </button>
        </div>
        {savedSearches.data?.length ? (
          savedSearches.data.map((saved) => (
            <button
              aria-current={pendingSearchId === saved.id ? "page" : undefined}
              className="nav-item"
              key={saved.id}
              onClick={() =>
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
                )
              }
              title={saved.name}
              type="button"
            >
              <Sparkles aria-hidden="true" />
              <span className="nav-label">{saved.name}</span>
              {saved.unread ? <span className="nav-unread">{saved.unread}</span> : null}
            </button>
          ))
        ) : (
          <p className="px-2 py-1 text-[12px] text-[var(--text-tertiary)]">{t("savedSearchesEmpty")}</p>
        )}
      </div>
      <div className="mt-auto nav-group">
        <NavItem
          icon={<Settings aria-hidden="true" />}
          label={t("navSettings")}
          screen="settings"
          shortcut="Control+,"
        />
      </div>
    </nav>
  );
}
