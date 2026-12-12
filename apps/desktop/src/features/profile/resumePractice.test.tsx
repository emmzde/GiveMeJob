import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { resetAppUiStore, useAppUiStore } from "@/app/store/appUiStore";
import type { GapSkill, SkillGapReport } from "@/lib/career";
import { setActiveLocale, t } from "@/lib/i18n";
import { setTauriAdapterOverride } from "@/lib/tauri/adapter";
import { desktop, resume } from "@/test/desktop";
import { LearningPractice } from "./LearningPractice";
import { mergeProfileList, resumeWarning } from "./resumeReview";

const database: GapSkill = {
  skill: "PostgreSQL", category: "database", jobCount: 6, share: 0.6,
  salaryPremium: null, salarySample: 0, pairsWith: ["Python"],
};
const gap: SkillGapReport = {
  targetRoles: ["Backend Engineer"], targetJobs: 10, coverageSample: 8,
  strengths: [], gaps: [database],
  plan: [
    { phase: 1, skill: database, reason: "demand" },
    { phase: 2, skill: { ...database, skill: "React", category: "frontend", pairsWith: [] }, reason: "demand" },
  ],
  coverageNow: 0.5, coverageAfterPlan: 0.75, generatedAt: "2026-01-01T00:00:00Z",
};

afterEach(() => {
  setTauriAdapterOverride(null);
  resetAppUiStore();
});

describe("résumé review and learning practice", () => {
  it("preserves the draft, offers recognized languages and sends nothing until save", async () => {
    const { invoke } = desktop(true, { get_resume: resume });
    const nav = await screen.findByRole("navigation", { name: t("mainNavigation") });
    fireEvent.click(within(nav).getByText(t("navProfile")));
    const apply = await screen.findByRole("button", { name: t("applyResume") });
    fireEvent.change(screen.getByLabelText(t("headline")), { target: { value: "My reviewed title" } });
    fireEvent.change(screen.getByLabelText(t("years")), { target: { value: "2.5" } });
    fireEvent.click(apply);
    expect(screen.getByLabelText(t("years"))).toHaveValue(2.5);
    expect(screen.getByLabelText(t("headline"))).toHaveValue("My reviewed title");
    fireEvent.click(screen.getByRole("button", { name: /English$/ }));
    expect(invoke.mock.calls.flat()).not.toContain("save_profile");
    fireEvent.click(screen.getByRole("button", { name: t("saveProfile") }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("save_profile", {
      request: expect.objectContaining({ skills: ["Python", "English"], headline: "My reviewed title", yearsExperience: 2.5 }),
    }));
  });

  it("reports limits without truncating draft fields and localizes extraction warnings", () => {
    expect(mergeProfileList("Rust, Python", ["rust", "SQL"], 2)).toEqual({ text: "Rust, Python", skipped: true });
    expect(mergeProfileList("Rust, Python", ["SQL"], 1).text).toBe("Rust, Python");
    setActiveLocale("ru");
    expect(resumeWarning("review_dates")).toContain("даты");
    expect(resumeWarning("text_limit")).toContain("60 000");
  });

  it("turns actual demand and existing skills into exercises and a real catalog query", () => {
    setActiveLocale("en");
    const view = render(<LearningPractice gap={gap} />);
    expect(screen.getByText(/6 of 10 jobs/)).toBeVisible();
    expect(screen.getByText(/Build on Python/)).toBeVisible();
    expect(screen.getByText(/five records/)).toBeVisible();
    fireEvent.change(screen.getByRole("combobox"), { target: { value: "React" } });
    expect(screen.getByText(/one-screen prototype/)).toBeVisible();
    expect(screen.queryByText(/Build on Python/)).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Find jobs using this skill" }));
    expect(useAppUiStore.getState().pendingSearch?.draft.skills).toEqual(["React"]);
    expect(useAppUiStore.getState().screen).toBe("search");
    setActiveLocale("ru");
    view.rerender(<LearningPractice gap={{ ...gap, plan: gap.plan.slice(0, 1) }} />);
    expect(screen.getByText(/6 из 10 вакансий/)).toBeVisible();
    expect(screen.getByText(/пяти записях/)).toBeVisible();
    view.rerender(<LearningPractice gap={{ ...gap, plan: [] }} />);
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument();
  });
});
