import { QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { App } from "@/app/App";
import { createAppQueryClient } from "@/app/queryClient";
import { resetAppUiStore } from "@/app/store/appUiStore";
import { useToastStore } from "@/app/store/toastStore";
import { syncSummary, useAppSettings, useSaveSettings, useSystemEvents } from "@/features/sync/hooks";
import { jobText, onboardingSchedule } from "@/features/sync/presentation";
import { defaultLocale, setActiveLocale, t, type AppLocale } from "@/lib/i18n";
import { appSettingsSchema, defaultAppSettings, type JobSource, type SyncStatus } from "@/lib/system";
import { setTauriAdapterOverride } from "@/lib/tauri/adapter";
import contracts from "../../../../../tests/contracts/m2_ipc_contracts.json";
import { boardLink, sourceError, sourceReadyAt, sourceText as s } from "./sourcePresentation";
import { Sources } from "./Sources";

afterEach(() => {
  setTauriAdapterOverride(null);
  setActiveLocale(defaultLocale);
});

const idle: SyncStatus = {
  running: false, progress: null, lastRun: null, lastSuccessAt: null, nextAutoAt: null, visibleJobs: 0, auto: false, error: null,
};
const base: JobSource = {
  id: "jobicy", kind: "jobicy", board: null, label: "Jobicy", enabled: true, origin: "builtin",
  lastSuccessAt: null, lastAttemptAt: null, lastError: null, lastAdded: 0, lastClosed: 0,
  openJobs: 0, activeJobs: 0, staleJobs: 0, lastFetched: null, lastUpdated: 0, nextEligibleAt: null, coverage: null,
};
const board: JobSource = { ...base, id: "lever:acme", kind: "lever", board: "acme", label: "Acme", origin: "user" };
const trudvsem: JobSource = { ...base, id: "trudvsem", kind: "trudvsem", label: "Работа России", enabled: false };
const valid = contracts.valid;
const time = "2026-12-12T11:00:00Z";

function SettingsHarness() {
  useSystemEvents();
  const settings = useAppSettings();
  const save = useSaveSettings();
  return <Sources settings={settings.data} onSave={save.mutate} saving={save.isPending} />;
}

function setup(rows: JobSource[], fullApp = false, locale: AppLocale = defaultLocale) {
  resetAppUiStore();
  setActiveLocale(locale);
  useToastStore.setState({ toasts: [] });
  const listeners = new Map<string, (payload: unknown) => void>();
  const data: Record<string, unknown> = {
    open_support_link: null, list_sources: rows, sync_status: idle, sync_start: { ...idle, running: true }, add_source: board, remove_source: null,
    app_settings: { ...defaultAppSettings, onboardingCompleted: true }, catalog_status: { ...valid.catalogStatus, totalJobs: 0, sourceFrozenAt: null },
    search_jobs: { items: [], nextCursor: null, total: 0 }, get_filter_options: valid.filterOptions,
    get_profile: null, get_job: valid.jobDetail, application_for_job: null, list_applications: [],
    list_saved_searches: [], unread_alert_count: 0, last_update_info: null, get_match_breakdowns: [],
  };
  const invoke = vi.fn(async (command: string, args?: Record<string, unknown>) => {
    if (command === "save_app_settings") return (data.app_settings = appSettingsSchema.parse(args?.request));
    if (command === "set_sources_enabled") {
      const request = args!.request as { ids: string[]; enabled: boolean };
      return (data.list_sources = (data.list_sources as JobSource[]).map((row) =>
        request.ids.includes(row.id) ? { ...row, enabled: request.enabled } : row,
      ));
    }
    if (command === "add_source") data.list_sources = [...rows, board];
    if (!(command in data)) throw Error(command);
    return data[command];
  });
  setTauriAdapterOverride({
    isAvailable: () => true, invoke,
    listen: async (event, callback) => {
      listeners.set(event, callback);
      return () => { listeners.delete(event); };
    },
  });
  render(<QueryClientProvider client={createAppQueryClient()}>{fullApp ? <App /> : <SettingsHarness />}</QueryClientProvider>);
  return { data, invoke, listeners };
}

it("reads old profiles and rejects unsupported minute or hour values", () => {
  const legacy = { ...defaultAppSettings, syncIntervalHours: 12, syncIntervalMinutes: undefined };
  expect(appSettingsSchema.parse(legacy)).toMatchObject({ syncIntervalHours: 12 });
  expect(onboardingSchedule(legacy)).toContain("12 " + t("hours"));
  expect(appSettingsSchema.safeParse({ ...legacy, syncIntervalHours: 2 }).success).toBe(false);
  expect(appSettingsSchema.safeParse({ ...legacy, syncIntervalMinutes: 60 }).success).toBe(false);
  expect(appSettingsSchema.safeParse({ ...legacy, syncIntervalHours: 2, syncIntervalMinutes: 15 }).success).toBe(false);
});

it.each(["ru", "en"] as const)("saves minute overrides independently of provider minimums and returns to hours in %s", async (locale) => {
  const { invoke, data } = setup([{ ...base, id: "jobtech", kind: "jobtech", label: "Platsbanken" }], false, locale);
  const schedule = await screen.findByRole("switch", { name: t("autoSync") });
  expect(schedule).toHaveAttribute("aria-checked", "false");
  fireEvent.click(schedule);
  const interval = await screen.findByRole("combobox", { name: t("syncInterval") });
  expect(interval).toHaveValue("360");
  expect(within(interval).getAllByRole("option").map((option) => option.textContent)).toEqual([
    "15 " + jobText("minutes"), "30 " + jobText("minutes"),
    ...[1, 3, 6, 12, 24, 48].map((value) => value + " " + t("hours")),
  ]);
  expect(screen.getByText(jobText("scheduleLimits"))).toBeVisible();
  expect(screen.getByText(s("jobtech"))).toHaveTextContent("15");
  fireEvent.click(screen.getByRole("button", { name: s("details") + " · Platsbanken" }));
  expect(screen.getByText(s("jobtechCredit"))).toHaveTextContent("20");
  for (const [minutes, hours, override] of [[15, 6, 15], [30, 6, 30], [60, 1, null], [15, 1, 15], [720, 12, null]] as const) {
    await waitFor(() => expect(interval).toBeEnabled());
    fireEvent.change(interval, { target: { value: String(minutes) } });
    await waitFor(() => expect(interval).toHaveValue(String(minutes)));
    const saved = appSettingsSchema.parse(data.app_settings);
    expect(saved).toMatchObject({ syncIntervalHours: hours, syncIntervalMinutes: override, syncAuto: true });
    expect(onboardingSchedule(saved)).toContain(override ? override + " " + jobText("minutes") : hours + " " + t("hours"));
  }
  expect(invoke.mock.calls.some(([command]) => command === "sync_start")).toBe(false);
});

it("honors service eligibility and never exposes an unknown raw provider error", () => {
  expect(sourceReadyAt({ ...base, nextEligibleAt: time }, Date.parse(time) - 1)).toBe(time);
  expect(sourceReadyAt({ ...base, nextEligibleAt: time }, Date.parse(time))).toBeNull();
  expect(sourceError("http_503")).toBe("HTTP 503");
  expect(sourceError("unknown page text")).toBe(s("unknown"));
  expect(syncSummary({ ...idle, error: "sources_cooldown" }).title).toBe(s("cooldown"));
});

it("keeps disabled, untested, failed and confirmed feeds distinct and refreshes only the selected one", async () => {
  const { invoke, data, listeners } = setup([
    base,
    { ...base, kind: "himalayas", id: "himalayas", label: "Himalayas", enabled: false },
    { ...base, id: "remoteok", kind: "remoteok", label: "Remote OK", lastError: "rate_limited",
      lastAttemptAt: time, nextEligibleAt: "2099-01-01T00:00:00Z" },
    { ...base, id: "jobtech", kind: "jobtech", label: "Platsbanken", lastSuccessAt: time, coverage: "sample",
      lastFetched: 27, activeJobs: 16, openJobs: 16, staleJobs: 4 },
  ]);
  const row = (name: string) => within(screen.getByRole("article", { name }));
  await screen.findByRole("article", { name: "Jobicy" });
  expect(row("Jobicy").getByText(s("pending"))).toBeVisible();
  expect(row("Himalayas").getByText(s("off"))).toBeVisible();
  fireEvent.click(row("Himalayas").getByRole("button", { name: s("details") + " · Himalayas" }));
  expect(row("Himalayas").getByText(s("himalayasCredit"))).toBeVisible();
  expect(invoke.mock.calls.some(([command]) => command === "open_support_link")).toBe(false);
  fireEvent.click(row("Himalayas").getByRole("button", { name: "Himalayas" }));
  expect(invoke).toHaveBeenCalledWith("open_support_link", { link: "himalayas" });
  expect(row("Remote OK").getByText(s("failed"))).toBeVisible();
  expect(row("Remote OK").getByRole("button", { name: s("refresh") + " Remote OK" })).toBeDisabled();
  expect(row("Platsbanken").getByText(s("ok"))).toBeVisible();
  expect(row("Platsbanken").getByText(/27/)).toHaveTextContent(s("sample"));
  expect(row("Platsbanken").getByText(/16.*4/)).toBeVisible();
  expect(invoke.mock.calls.some(([command]) => command === "sync_start")).toBe(false);
  fireEvent.click(row("Jobicy").getByRole("button", { name: s("refresh") + " Jobicy" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("sync_start", { sourceIds: ["jobicy"] }));
  data.list_sources = [{ ...base, lastError: "network", lastAttemptAt: time }];
  act(() => listeners.get("sync://finished")!({ ...idle, error: "worker" }));
  await waitFor(() => expect(row("Jobicy").getByText(s("failed"))).toBeVisible());
});

it.each(["ru", "en"] as const)("describes the change window and keeps trudvsem opt-in in %s", async (locale) => {
  const { invoke } = setup([trudvsem], false, locale);
  const group = within(await screen.findByRole("region", { name: s("feeds") }));
  const row = within(group.getByRole("article", { name: trudvsem.label }));
  const enabled = row.getByRole("switch");
  const refresh = row.getByRole("button", { name: s("refresh") + " " + trudvsem.label });
  expect(enabled).toHaveAttribute("aria-checked", "false");
  expect(refresh).toBeDisabled();
  expect(row.getByText(s("trudvsem"))).toHaveTextContent(/300.*72.*6/u);
  fireEvent.click(row.getByRole("button", { name: s("details") + " · " + trudvsem.label }));
  expect(row.getByText(s("trudvsemCredit"))).toHaveTextContent(locale === "ru" ? /изменения, а не публикации/u : /date last changed/u);
  expect(row.getByText(s("trudvsemCredit"))).toHaveTextContent("trudvsem.ru");
  fireEvent.click(enabled);
  await waitFor(() => expect(refresh).toBeEnabled());
  expect(invoke).toHaveBeenCalledWith("set_sources_enabled", { request: { ids: ["trudvsem"], enabled: true } });
  expect(invoke.mock.calls.some(([command]) => command === "sync_start" || command === "open_support_link")).toBe(false);
  fireEvent.click(refresh);
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("sync_start", { sourceIds: ["trudvsem"] }));
});

it("does not silently enable legacy boards or other unlicensed sources through the feed group", async () => {
  const { invoke } = setup([
    base, { ...base, id: "remotive", kind: "remotive", label: "Remotive", enabled: false },
    trudvsem,
    { ...board, enabled: false, origin: "seed" },
    { ...base, enabled: false, id: "arbeitnow", kind: "arbeitnow", label: "Arbeitnow" },
  ]);
  fireEvent.click(await screen.findByRole("button", { name: t("enableAll") }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_sources_enabled", {
    request: { ids: ["jobicy", "remotive", "trudvsem"], enabled: true },
  }));
  const control = screen.getByRole("switch", { name: "Acme" });
  await waitFor(() => expect(control).toBeEnabled());
  expect(control).toHaveAttribute("aria-checked", "false");
  fireEvent.click(control);
  const dialog = within(await screen.findByRole("dialog"));
  expect(dialog.getByRole("button", { name: s("enable") })).toBeDisabled();
  fireEvent.click(dialog.getByRole("button", { name: t("cancel") }));
  expect(invoke.mock.calls.filter(([command]) => command === "set_sources_enabled")).toHaveLength(1);
});

it("allows only an authorized board URL, probes on submit and leaves it intact if removal is cancelled", async () => {
  expect(boardLink("https://job-boards.greenhouse.io/Example")?.id).toBe("greenhouse:example");
  expect(boardLink("https://jobs.ashbyhq.com/Example/")?.id).toBe("ashby:example");
  expect(boardLink("https://jobs.lever.co/Example/posting")).toBeNull();
  const { invoke } = setup([base]);
  await screen.findByRole("article", { name: "Jobicy" });
  fireEvent.click(screen.getByRole("button", { name: t("sourceAdd") }));
  const form = within(screen.getByRole("dialog"));
  const link = form.getByLabelText(t("sourceUrl"));
  const submit = form.getByRole("button", { name: s("verify") });
  fireEvent.change(link, { target: { value: "https://example.org/company" } });
  expect(submit).toBeDisabled();
  fireEvent.change(link, { target: { value: "https://jobs.lever.co/acme" } });
  expect(submit).toBeDisabled();
  fireEvent.click(form.getByRole("checkbox"));
  expect(invoke.mock.calls.some(([command]) => command === "add_source")).toBe(false);
  fireEvent.click(submit);
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("add_source", { request: { url: "https://jobs.lever.co/acme" } }));
  fireEvent.click(await screen.findByRole("button", { name: t("delete") + " Acme" }));
  fireEvent.click(within(await screen.findByRole("dialog", { name: s("remove") })).getByRole("button", { name: t("cancel") }));
  expect(invoke.mock.calls.some(([command]) => command === "remove_source")).toBe(false);
});

it("updates a real empty Search screen on the first import event without navigating or reloading", async () => {
  const { data, invoke, listeners } = setup([base], true);
  await screen.findByText(jobText("firstSync"));
  fireEvent.click(screen.getByRole("button", { name: t("syncNow") }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("sync_start", undefined));
  data.search_jobs = valid.searchPage;
  data.catalog_status = { ...valid.catalogStatus, totalJobs: 1, sourceFrozenAt: null };
  data.sync_status = { ...idle, visibleJobs: 1, lastSuccessAt: time };
  act(() => {
    listeners.get("library://changed")!({});
    listeners.get("sync://finished")!(data.sync_status);
  });
  await waitFor(() => expect(screen.getAllByText(valid.searchPage.items[0]!.title).length).toBeGreaterThan(0));
  expect(screen.queryByText(jobText("firstSync"))).toBeNull();
  expect(invoke.mock.calls.filter(([command]) => command === "sync_start")).toHaveLength(1);
});
