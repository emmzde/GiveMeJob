import { fireEvent, screen, within } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";

import { t, tf } from "@/lib/i18n";
import { setTauriAdapterOverride } from "@/lib/tauri/adapter";
import { desktop } from "@/test/desktop";
import fixtures from "../../../../../tests/contracts/m2_ipc_contracts.json";
import { matchCopy } from "./matchCopy";

afterEach(() => setTauriAdapterOverride(null));

const profile = {
  preferredRoles: ["Designer"], skills: [], seniority: null, remoteModes: [],
  country: null, city: null, salaryMinUsdYear: null, version: 1,
  createdAt: "2026-12-11T12:00:00Z", updatedAt: "2026-12-11T12:00:00Z",
};
const rows = [
  { ...fixtures.valid.searchPage.items[0]!, id: "42", title: "Senior" },
  { ...fixtures.valid.searchPage.items[0]!, id: "43", title: "Data engineer" },
];
const matches = rows.map((job, index) => {
  const role = index === 0 ? null : 0;
  return {
    jobId: job.id,
    breakdown: {
      score: role, confidence: "low", constraints: [], strengths: [], gaps: [],
      components: { skills: null, role, seniority: null, location: null, salary: null },
      skills: { matched: [], missing: [], matchedSoft: [], missingSoft: [] },
    },
  };
});

it("keeps an unscored listing distinct from a genuine zero through search, details and comparison", async () => {
  const { invoke } = desktop(true, {
    get_profile: profile,
    search_jobs: { items: rows, total: 2, nextCursor: null },
  });
  const fallback = invoke.getMockImplementation()!;
  const compared = rows.map((row, i) => ({
    job: { ...fixtures.valid.jobDetail, ...row }, breakdown: matches[i]!.breakdown, application: null,
  }));
  invoke.mockImplementation(async (command, args) => {
    if (command === "get_match_breakdowns") return matches;
    if (command === "get_match_breakdown") return matches.find(({ jobId }) => jobId === args?.jobId)?.breakdown;
    if (command === "get_job") return compared.find(({ job }) => job.id === args?.id)?.job;
    if (command === "compare_jobs") return compared;
    return fallback(command, args);
  });

  const noData = matchCopy().noData;
  const zero = tf("matchScoreLabel", { score: 0 });
  expect(await screen.findByText(noData)).toBeVisible();
  expect(await screen.findByLabelText(noData)).toHaveAttribute("data-level", "none");
  expect(screen.queryByRole("img", { name: zero })).toBeNull();
  fireEvent.click(await screen.findByRole("button", { name: t("compare") }));
  fireEvent.click(screen.getByText("Data engineer"));
  expect(await screen.findByRole("img", { name: zero })).toBeVisible();
  fireEvent.click(await screen.findByRole("button", { name: t("compare") }));
  fireEvent.click(await screen.findByRole("button", { name: t("compareOpen") }));
  const table = within(await screen.findByRole("table", { name: t("comparison") }));
  expect(table.getByText(noData)).toBeVisible();
  expect(table.getAllByText("0%")).toHaveLength(1);
  expect(table.queryByText(t("compareBest"))).toBeNull();
});

it("shows no recommendation score or personal skill gaps without evidence, retaining real zeros", async () => {
  desktop(true, {
    get_profile: profile,
    recommendations: [
      { job: rows[1], score: 0, matched: [], missing: [], blockers: 0, sampleSize: 1 },
      { job: rows[0], score: null, matched: [], missing: ["Python"], blockers: 0, sampleSize: 1 },
    ],
  });
  fireEvent.click(await screen.findByText(t("navForYou")));
  const list = within(await screen.findByRole("list", { name: t("navForYou") }));
  expect(list.getByLabelText(matchCopy().noData)).toHaveTextContent("—");
  expect(list.getByLabelText(tf("matchScoreLabel", { score: 0 }))).toHaveTextContent("0%");
  expect(list.queryByText("Python")).toBeNull();
  expect(screen.getByText(tf("marketRecommendationsScope", { count: 1 }))).toBeVisible();
});
