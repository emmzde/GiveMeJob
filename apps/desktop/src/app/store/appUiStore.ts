import { create } from "zustand";

import type { SearchDraft } from "@/features/feed/searchDraft";
import type { JobId } from "@/lib/catalog";
import { defaultLocale, setActiveLocale, type AppLocale } from "@/lib/i18n";

export type AppScreen =
  "search" | "foryou" | "inbox" | "board" | "calendar" | "insights" | "profile" | "studio" | "settings";
export type AppTheme = "system" | "light" | "dark";
export type StudioTool = "tailor" | "letter" | "interview" | "review" | "outlook" | "documents";
export type SettingsSection = "general" | "sources" | "emmy" | "notifications" | "data" | "updates" | "about";

export const MAX_COMPARE = 4;

interface AppUiState {
  screen: AppScreen;
  welcomeCompleted: boolean;
  selectedId: JobId | null;
  detailOpen: boolean;
  sidebarCollapsed: boolean;
  activeSearchId: string | null;
  emmyOpen: boolean;
  emmyExpanded: boolean;
  theme: AppTheme;
  language: AppLocale;
  commandPaletteOpen: boolean;
  shortcutsOpen: boolean;
  compareIds: JobId[];
  compareOpen: boolean;
  applicationId: string | null;
  newApplicationOpen: boolean;
  studio: { tool: StudioTool; jobId: JobId | null };
  settingsSection: SettingsSection;
  pendingSearch: { draft: SearchDraft; savedSearchId: string | null } | null;
  completeWelcome(): void;
  setScreen(screen: AppScreen): void;
  selectJob(selectedId: JobId | null): void;
  setDetailOpen(open: boolean): void;
  toggleSidebar(): void;
  setEmmyOpen(open: boolean): void;
  toggleEmmy(): void;
  setTheme(theme: AppTheme): void;
  setLanguage(language: AppLocale): void;
  setCommandPaletteOpen(open: boolean): void;
  setShortcutsOpen(open: boolean): void;
  toggleCompare(jobId: JobId): void;
  clearCompare(): void;
  setCompareOpen(open: boolean): void;
  openApplication(id: string | null): void;
  openStudio(tool: StudioTool, jobId?: JobId | null): void;
  openSettings(section: SettingsSection): void;
  runSearch(draft: SearchDraft, savedSearchId?: string | null): void;
  consumePendingSearch(): void;
}

const languageStorageKey = "givemejob.ui-language";
const themeStorageKey = "givemejob.ui-theme";
const welcomeStorageKey = "givemejob.welcome-completed";

function readStorage(key: string): string | null {
  if (typeof window === "undefined") return null;
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeStorage(key: string, value: string): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // The preference still applies to the current session when storage is unavailable.
  }
}

function readStoredLanguage(): AppLocale {
  const stored = readStorage(languageStorageKey);
  return stored === "en" || stored === "ru" ? stored : defaultLocale;
}

function readStoredTheme(): AppTheme {
  const stored = readStorage(themeStorageKey);
  return stored === "light" || stored === "dark" || stored === "system" ? stored : "dark";
}

const initialLanguage = readStoredLanguage();
setActiveLocale(initialLanguage);

type InitialState = Omit<
  AppUiState,
  | "completeWelcome"
  | "setScreen"
  | "selectJob"
  | "setDetailOpen"
  | "toggleSidebar"
  | "setEmmyOpen"
  | "toggleEmmy"
  | "setTheme"
  | "setLanguage"
  | "setCommandPaletteOpen"
  | "setShortcutsOpen"
  | "toggleCompare"
  | "clearCompare"
  | "setCompareOpen"
  | "openApplication"
  | "openStudio"
  | "openSettings"
  | "runSearch"
  | "consumePendingSearch"
>;

function initialState(): InitialState {
  return {
    screen: "search",
    welcomeCompleted: readStorage(welcomeStorageKey) === "1",
    selectedId: null,
    detailOpen: true,
    sidebarCollapsed: readStorage("givemejob.sidebar-collapsed") === "1",
    activeSearchId: null,
    emmyOpen: false,
    emmyExpanded: false,
    theme: readStoredTheme(),
    language: readStoredLanguage(),
    commandPaletteOpen: false,
    shortcutsOpen: false,
    compareIds: [],
    compareOpen: false,
    applicationId: null,
    newApplicationOpen: false,
    studio: { tool: "tailor", jobId: null },
    settingsSection: "general",
    pendingSearch: null,
  };
}

export const useAppUiStore = create<AppUiState>((set) => ({
  ...initialState(),
  completeWelcome: () => {
    writeStorage(welcomeStorageKey, "1");
    set({ welcomeCompleted: true });
  },
  setScreen: (screen) =>
    set((state) => ({
      screen,
      emmyExpanded: false,
      applicationId: null,
      newApplicationOpen: false,
      ...(screen === "studio" ? { studio: { ...state.studio, jobId: state.selectedId } } : {}),
    })),
  selectJob: (selectedId) => set({ selectedId, detailOpen: selectedId !== null ? true : false }),
  toggleSidebar: () =>
    set(({ sidebarCollapsed }) => {
      writeStorage("givemejob.sidebar-collapsed", sidebarCollapsed ? "0" : "1");
      return { sidebarCollapsed: !sidebarCollapsed };
    }),
  setDetailOpen: (detailOpen) => set({ detailOpen }),
  setEmmyOpen: (emmyOpen) => set({ emmyOpen, emmyExpanded: false }),
  toggleEmmy: () => set((state) => ({ emmyOpen: !state.emmyOpen, emmyExpanded: false })),
  setTheme: (theme) => {
    writeStorage(themeStorageKey, theme);
    set({ theme });
  },
  setLanguage: (language) => {
    setActiveLocale(language);
    writeStorage(languageStorageKey, language);
    set({ language });
  },
  setCommandPaletteOpen: (commandPaletteOpen) => set({ commandPaletteOpen }),
  setShortcutsOpen: (shortcutsOpen) => set({ shortcutsOpen }),
  toggleCompare: (jobId) =>
    set((state) => {
      if (state.compareIds.includes(jobId)) return { compareIds: state.compareIds.filter((id) => id !== jobId) };
      if (state.compareIds.length >= MAX_COMPARE) return {};
      return { compareIds: [...state.compareIds, jobId] };
    }),
  clearCompare: () => set({ compareIds: [], compareOpen: false }),
  setCompareOpen: (compareOpen) => set({ compareOpen }),
  openApplication: (applicationId) => set({ applicationId }),
  openStudio: (tool, jobId = null) =>
    set({ screen: "studio", emmyExpanded: false, studio: { tool, jobId }, applicationId: null }),
  openSettings: (settingsSection) =>
    set({ screen: "settings", emmyExpanded: false, settingsSection, applicationId: null }),
  runSearch: (draft, savedSearchId = null) =>
    set({
      screen: "search",
      emmyExpanded: false,
      activeSearchId: savedSearchId,
      pendingSearch: { draft, savedSearchId },
      applicationId: null,
    }),
  consumePendingSearch: () => set({ pendingSearch: null }),
}));

export function resetAppUiStore({ welcomeCompleted = true }: { welcomeCompleted?: boolean } = {}): void {
  setActiveLocale(defaultLocale);
  useAppUiStore.setState({ ...initialState(), language: defaultLocale, theme: "dark", welcomeCompleted });
}
