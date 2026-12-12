import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";

import { useAppUiStore } from "@/app/store/appUiStore";
import { t, tf } from "@/lib/i18n";
import { setTauriAdapterOverride } from "@/lib/tauri/adapter";
import { application, desktop } from "@/test/desktop";
import contracts from "../../../../../tests/contracts/m2_ipc_contracts.json";

afterEach(() => setTauriAdapterOverride(null));

const generatedAt = "2026-12-11T12:00:00Z";
const snapshotAt = "2025-07-29T12:00:00Z";
const evidence = {
  snapshotJobs: 9, snapshotAt, staleJobs: 7, datedJobs: 11,
  earliestPostedAt: "2025-01-11T00:00:00Z", latestPostedAt: "2025-07-23T00:00:00Z",
};
const source = { key: "greenhouse", count: 6, share: 1 };
const salary = {
  sampleSize: 6, p10: 40000, p25: 55000, median: 60000, p75: 72000, p90: 94000, mean: 65000,
  sources: [source], currencies: [{ key: "USD", count: 6, share: 1 }],
};
const market = {
  total: 12, withSalary: 6, generatedAt, evidence, salary, recentJobs: 0,
  bySeniority: [], workModes: [], employmentTypes: [], topCompanies: [], topTitles: [],
  byCountry: [{ key: "US", count: 8, sampleSize: 6, salary }, { key: "CA", count: 4, sampleSize: 2, salary: null }],
  sources: [source], weekly: [{ weekStart: "2025-07-21T00:00:00Z", count: 3 }],
  skills: [{ skill: "Python", count: 6, share: 0.5, recentShare: null, category: "language" }], softSkills: [],
};
const person = {
  preferredRoles: ["Backend"], skills: ["Python"], remoteModes: [], salaryMinUsdYear: 140000, seniority: null,
  city: null, country: null, version: 3, createdAt: generatedAt, updatedAt: generatedAt,
};

it("shows the actual snapshot, data period and salary sources, including n for a suppressed group", async () => {
  desktop(true, { market_overview: market });
  fireEvent.click(await screen.findByText(t("navInsights")));
  expect(await screen.findByText(tf("marketStale", { count: 7 }))).toBeVisible();
  expect(screen.getByText(/2025.*9$/u)).toBeVisible();
  fireEvent.click(screen.getByRole("tab", { name: t("skills") }));
  expect(await screen.findByText(tf("marketRecentScope", { count: 0 }))).toBeVisible();
  fireEvent.click(screen.getByRole("tab", { name: t("salaries") }));
  const countries = within(await screen.findByRole("table", { name: t("country") }));
  const ca = countries.getByText("CA").closest("tr")!;
  expect(within(ca).getByText("2")).toBeVisible();
  expect(within(ca).getByText("—")).toBeVisible();
  fireEvent.click(countries.getByText("6"));
  expect(countries.getByText("Greenhouse · 6")).toBeVisible();
});

it("leads a zero-job install to Sources without initiating a sync", async () => {
  const { invoke } = desktop(true, { market_overview: { ...market, total: 0, withSalary: 0, salary: null } });
  fireEvent.click(await screen.findByText(t("navInsights")));
  await screen.findByText(t("marketNoJobs"));
  fireEvent.click(screen.getByRole("button", { name: t("syncOpenSources") }));
  expect(useAppUiStore.getState()).toMatchObject({ screen: "settings", settingsSection: "sources" });
  expect(invoke.mock.calls.map(([command]) => command)).not.toContain("sync_start");
});

it("shows the smaller coverage denominator and takes plan skills to the real local job search", async () => {
  const skill = {
    skill: "Kubernetes", jobCount: 7, category: "cloud", share: 7 / 12, salarySample: 4,
    salaryPremium: null, comparisonSample: 2, pairsWith: ["Python"],
  };
  const { invoke } = desktop(true, {
    market_overview: market, get_profile: person,
    career_report: {
      roleFits: [], salaryForTarget: salary, expectedSalaryPercentile: 1,
      gap: {
        targetRoles: ["Backend"], targetJobs: 12, evidence, coverageSample: 8, salarySample: 6,
        strengths: [], gaps: [skill], plan: [{ skill, reason: "high_demand", phase: 1 }],
        coverageNow: 0.25, coverageAfterPlan: 0.75, generatedAt,
      },
    },
  });
  fireEvent.click(await screen.findByText(t("navInsights")));
  fireEvent.click(await screen.findByRole("tab", { name: t("plan") }));
  await screen.findByText(tf("marketCoverageScope", { count: 8 }));
  fireEvent.click(screen.getByRole("button", { name: /Найти вакансии с этим навыком|Find jobs using this skill/u }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("search_jobs", {
    request: expect.objectContaining({ skills: ["Kubernetes"] }),
  }));
});

it("labels unconfirmed recommendations and opens their actual job ID", async () => {
  const job = contracts.valid.searchPage.items[0]!;
  const { invoke } = desktop(true, {
    get_profile: person,
    recommendations: [{
      job: { ...job, id: application.jobId, status: "stale" }, sampleSize: 51, snapshotAt, score: 78,
      matched: ["Python"], missing: ["Kubernetes"], blockers: 0,
    }],
  });
  await waitFor(() => expect(useAppUiStore.getState().selectedId).toBe(application.jobId));
  fireEvent.click(await screen.findByText(t("navForYou")));
  expect(await screen.findByText(tf("marketRecommendationsScope", { count: 51 }))).toBeVisible();
  const list = await screen.findByRole("list", { name: t("navForYou") });
  const layout = list.closest(".jobs-layout");
  expect(layout).toHaveAttribute("data-inspecting", "false");
  expect(within(list).getByText(/2025/u)).toBeVisible();
  fireEvent.click(within(list).getByRole("button"));
  expect(layout).toHaveAttribute("data-inspecting", "true");
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("get_job", { id: application.jobId }));
});
