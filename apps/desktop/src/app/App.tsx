import { lazy, Suspense } from "react";

import { AppShell } from "@/app/AppShell";
import { Onboarding } from "@/app/Onboarding";
import { useAppUiStore } from "@/app/store/appUiStore";
import type { AppScreen } from "@/app/store/appUiStore";
import { useDocumentTheme } from "@/app/theme";
import { useCatalogStatus } from "@/features/catalog/hooks/useCatalogStatus";
import { SearchScreen } from "@/features/feed/SearchScreen";
import { useAppSettings } from "@/features/sync/hooks";
import { isDesktop } from "@/lib/ipc";

const ForYouScreen = lazy(() => import("@/features/foryou/ForYouScreen").then((m) => ({ default: m.ForYouScreen })));
const InboxScreen = lazy(() => import("@/features/inbox/InboxScreen").then((m) => ({ default: m.InboxScreen })));
const BoardScreen = lazy(() => import("@/features/board/BoardScreen").then((m) => ({ default: m.BoardScreen })));
const CalendarScreen = lazy(() => import("@/features/calendar/CalendarScreen").then((m) => ({ default: m.CalendarScreen })));
const InsightsScreen = lazy(() => import("@/features/insights/InsightsScreen").then((m) => ({ default: m.InsightsScreen })));
const ProfileScreen = lazy(() => import("@/features/profile/ProfileScreen").then((m) => ({ default: m.ProfileScreen })));
const StudioScreen = lazy(() => import("@/features/studio/StudioScreen").then((m) => ({ default: m.StudioScreen })));
const SettingsScreen = lazy(() => import("@/features/settings/SettingsScreen").then((m) => ({ default: m.SettingsScreen })));

function ScreenFallback() {
  return (
    <div className="screen" role="status">
      <div className="screen-header">
        <span className="skeleton h-4 w-40" />
      </div>
      <div className="grid gap-3 p-6">
        <span className="skeleton h-10" />
        <span className="skeleton h-10" />
        <span className="skeleton h-10 w-2/3" />
      </div>
    </div>
  );
}

function OtherScreen({ screen }: { screen: Exclude<AppScreen, "search"> }) {
  switch (screen) {
    case "foryou":
      return <ForYouScreen />;
    case "inbox":
      return <InboxScreen />;
    case "board":
      return <BoardScreen />;
    case "calendar":
      return <CalendarScreen />;
    case "insights":
      return <InsightsScreen />;
    case "profile":
      return <ProfileScreen />;
    case "studio":
      return <StudioScreen />;
    case "settings":
      return <SettingsScreen />;
  }
}

function Workspace() {
  const screen = useAppUiStore((state) => state.screen);
  const language = useAppUiStore((state) => state.language);
  const catalogStatus = useCatalogStatus();
  const catalog = { status: catalogStatus.data, isPending: catalogStatus.isPending, isError: catalogStatus.isError };

  return (
    <AppShell catalog={catalog} key={language}>
      <SearchScreen
        active={screen === "search"}
        catalog={catalog}
        isRecovering={catalogStatus.isRecovering}
        recoverCatalog={catalogStatus.recoverCatalog}
      />
      {screen !== "search" ? (
        <Suspense fallback={<ScreenFallback />}>
          <OtherScreen screen={screen} />
        </Suspense>
      ) : null}
    </AppShell>
  );
}

export function App() {
  const welcomeCompleted = useAppUiStore((state) => state.welcomeCompleted);
  const theme = useAppUiStore((state) => state.theme);
  const settings = useAppSettings();
  useDocumentTheme(theme);

  if (isDesktop() && settings.isPending) return <div className="onboarding" aria-busy="true" />;
  const onboarded = isDesktop() ? (settings.data?.onboardingCompleted ?? false) : welcomeCompleted;
  if (!onboarded) return <Onboarding upgrade={welcomeCompleted} />;
  return <Workspace />;
}
