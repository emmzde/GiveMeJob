import { useQuery } from "@tanstack/react-query";
import {
  BarChart3,
  Bell,
  CalendarDays,
  ChevronDown,
  FileUser,
  KanbanSquare,
  Plus,
  Search,
  Settings,
  Bookmark,
  Star,
  Wand2,
} from "lucide-react";
import { useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import type { AppScreen } from "@/app/store/appUiStore";
import { createSearchDraft } from "@/features/feed/searchDraft";
import { t } from "@/lib/i18n";
import { workspaceApi, workspaceKeys } from "@/lib/workspace";

// Move focus without leaving the current screen. Enter/Space still activate a
// native button, so keyboard browsing never discards an in-progress edit.
function focusSection(event: KeyboardEvent<HTMLElement>) {
  if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
  if (!["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) return;
  const items = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>(".nav-item:not(:disabled)"))
    .filter((item) => !item.closest("[hidden]"));
  const index = items.indexOf(event.target as HTMLButtonElement);
  if (index < 0) return;
  event.preventDefault();
  const next = {
    Home: 0,
    End: items.length - 1,
    ArrowUp: (index - 1 + items.length) % items.length,
    ArrowDown: (index + 1) % items.length,
  }[event.key];
  if (next !== undefined) items[next]?.focus();
}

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
  const activeSearch = useAppUiStore((s) => s.activeSearchId);
  const setScreen = useAppUiStore((state) => state.setScreen);
  return (
    <button
      aria-label={label}
      aria-current={current === screen && !(screen === "search" && activeSearch) ? "page" : undefined}
      aria-keyshortcuts={shortcut}
      className={`nav-item ${className ?? ""}`}
      onClick={() => {
        if (screen === "search" && activeSearch) useAppUiStore.getState().runSearch(createSearchDraft());
        else setScreen(screen);
      }}
      title={shortcut ? label + " (" + shortcut.replace("Control", "Ctrl") + ")" : label}
      type="button"
    >
      {icon}
      <span className="nav-label">{label}</span>
      {unread ? <span className="nav-unread">{unread > 99 ? "99+" : unread}</span> : null}
      {!unread && !count && shortcut ? (
        <span className="nav-hint" aria-hidden="true">
          <kbd className="nav-key">{shortcut.replace("Control+", "Ctrl ")}</kbd>
        </span>
      ) : null}
      {!unread && count ? <span className="nav-count">{count}</span> : null}
    </button>
  );
}

// Animate one independent selection layer instead of transitioning the row
// heights. Keyboard focus and layout reach their destination on the first frame.
function useNavigationMotion() {
  const navRef = useRef<HTMLElement>(null);
  const previousRef = useRef<HTMLElement | null>(null);
  const screen = useAppUiStore((s) => s.screen);
  const activeId = useAppUiStore((s) => s.activeSearchId);
  const collapsed = useAppUiStore((s) => s.sidebarCollapsed);

  useLayoutEffect(() => {
    const nav = navRef.current;
    const selection = nav?.querySelector<HTMLElement>(".nav-travel");
    if (!nav || !selection) return;
    const current = nav.querySelector<HTMLElement>('[aria-current="page"]');
    const previous = previousRef.current;
    previousRef.current = current;
    if (!current || !previous?.isConnected || current === previous || !selection.animate) return;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;

    const origin = nav.getBoundingClientRect();
    const from = previous.getBoundingClientRect();
    const to = current.getBoundingClientRect();
    if (!from.width || !to.width) return;
    const frame = (rect: DOMRect) => {
      const x = rect.left - origin.left;
      const y = rect.top - origin.top;
      return `translate3d(${x}px,${y}px,0) scale(${rect.width / to.width},${rect.height / to.height})`;
    };
    selection.style.width = to.width + "px";
    selection.style.height = to.height + "px";
    nav.dataset.travelling = "true";
    const animation = selection.animate(
      [{ transform: frame(from) }, { transform: frame(to) }],
      { duration: Math.min(355, 230 + Math.abs(to.top - from.top) * 0.36), easing: "cubic-bezier(.2,.82,.22,1)" },
    );
    const finish = () => {
      delete nav.dataset.travelling;
      animation.cancel();
    };
    animation.onfinish = finish;
    nav.addEventListener("scroll", finish, { capture: true, once: true });
    return () => {
      nav.removeEventListener("scroll", finish, true);
      animation.onfinish = null;
      finish();
    };
  }, [activeId, collapsed, screen]);

  return navRef;
}

export function NavigationSidebar() {
  const navRef = useNavigationMotion();
  const [showSaved, setShowSaved] = useState(true);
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
  const activeId = useAppUiStore((s) => (s.screen === "search" ? s.activeSearchId : null));
  const activeCount = applications.data?.filter((item) => !item.archived && item.stage !== "rejected").length ?? 0;

  return (
    <nav aria-label={t("mainNavigation")} className="sidebar" id="workspace-navigation" onKeyDown={focusSection} ref={navRef}>
      <span className="nav-travel" aria-hidden="true" />
      <div className="nav-scroll">
        <div className="nav-group">
          <div className="nav-group-title">{t("exploreGroup")}</div>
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
          <div className="nav-group-title">{t("workspaceGroup")}</div>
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
          <div className="nav-group-title">{t("careerGroup")}</div>
          <NavItem icon={<FileUser aria-hidden="true" />} label={t("navProfile")} screen="profile" shortcut="Control+7" />
          <NavItem
            className="nav-item-emmy"
            icon={<Wand2 aria-hidden="true" />}
            label={t("navStudio")}
            screen="studio"
            shortcut="Control+8"
          />
        </div>
        <div className="nav-group nav-saved">
          <div className="nav-group-title">
            <button
              aria-expanded={showSaved}
              aria-controls="saved-searches"
              className="saved-toggle"
              title={t("savedSearches")}
              onClick={() => setShowSaved((shown) => !shown)}
              type="button"
            >
              <ChevronDown aria-hidden="true" />
              <span>{t("savedSearches")}</span>
            </button>
            <button
              aria-label={t("newSearch")}
              className="btn btn-ghost btn-sm btn-icon"
              onClick={() => runSearch(createSearchDraft(), null)}
              title={t("newSearch")}
              type="button"
            >
              <Plus aria-hidden="true" />
            </button>
          </div>
          <div id="saved-searches" className="saved-searches" hidden={!showSaved}>
            {savedSearches.data?.length ? (
              savedSearches.data.map((saved) => (
                <button
                  aria-label={saved.name}
                  aria-current={activeId === saved.id ? "page" : undefined}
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
                  <Bookmark aria-hidden="true" />
                  <span className="nav-label">{saved.name}</span>
                  {saved.unread ? <span className="nav-unread">{saved.unread > 99 ? "99+" : saved.unread}</span> : null}
                </button>
              ))
            ) : (
              <p className="saved-hint">{t("savedSearchesEmpty")}</p>
            )}
          </div>
        </div>
      </div>
      <div className="nav-footer">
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
