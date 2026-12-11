import { fireEvent, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { desktop } from "@/test/desktop";
import { setTauriAdapterOverride } from "@/lib/tauri/adapter";
import { t } from "@/lib/i18n";

afterEach(() => setTauriAdapterOverride(null));

const generatedAt = "2026-12-11T12:00:00Z";
const report = {
  roleFits: [],
  salaryForTarget: null,
  expectedSalaryPercentile: null,
  gap: {
    targetRoles: ["Backend"],
    targetJobs: 42,
    strengths: [],
    gaps: [],
    plan: [],
    coverageNow: 0.5,
    coverageAfterPlan: 0.7,
    generatedAt,
  },
};
const summary = {
  id: "outlook",
  kind: "career_outlook",
  jobId: null,
  title: "Backend engineer",
  createdAt: generatedAt,
  updatedAt: generatedAt,
};

it("reads stored outlooks with the original market report and flags unsupported numbers", async () => {
  desktop(true, {
    list_documents: [summary],
    get_document: {
      ...summary,
      content: {
        report,
        outlook: {
          headline: "Your career options",
          outlook: [],
          opportunities: [],
          risks: [],
          nextSteps: [],
          unverifiedNumbers: ["95%"],
          provenance: { provider: "test", model: "sample" },
        },
      },
    },
  });
  fireEvent.click(await screen.findByText(t("navStudio")));
  fireEvent.click(await screen.findByRole("button", { name: t("documents") }));
  fireEvent.click(await screen.findByText("Backend engineer"));
  expect(await screen.findByText("Your career options")).toBeVisible();
  expect(screen.getByText(t("unsupported"))).toBeVisible();
  expect(screen.getByText(/Sample|Выборка/)).toHaveTextContent("42");
});

it("reports a missing salary sample and keeps filter scope across tabs", async () => {
  const { invoke } = desktop(true, {
    market_overview: {
      total: 3,
      withSalary: 1,
      skills: [],
      softSkills: [],
      salary: null,
      bySeniority: [],
      byCountry: [],
      workModes: [],
      employmentTypes: [],
      topCompanies: [],
      topTitles: [],
      sources: [],
      weekly: [{ weekStart: generatedAt, count: 3 }],
      generatedAt,
    },
  });
  fireEvent.click(await screen.findByText(t("navInsights")));
  await screen.findByText(t("weeklyJobs"));
  fireEvent.change(screen.getByLabelText(t("jobTitle")), { target: { value: "Backend" } });
  fireEvent.click(screen.getByText(t("filtersApply")));
  fireEvent.click(screen.getByRole("tab", { name: t("salaries") }));
  expect(await screen.findByText(t("noSample"))).toBeVisible();
  expect(invoke).toHaveBeenCalledWith("market_overview", { request: expect.objectContaining({ role: "Backend" }) });
});
