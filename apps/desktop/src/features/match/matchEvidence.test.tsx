import { fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { bestMatch } from "@/features/compare/bestMatch";
import { defaultLocale, setActiveLocale, t } from "@/lib/i18n";
import type { MatchBreakdown } from "@/lib/match";
import { MatchScore } from "./MatchScore";
import { MatchSection } from "./MatchSection";
import { constraintLabel, matchLevel } from "./matchPresentation";

const match: MatchBreakdown = {
  score: 67,
  components: { skills: 50, role: 100, salary: null, seniority: null, location: null },
  skills: { matched: ["Python"], missing: ["SQL"], matchedSoft: ["English"], missingSoft: ["German"] },
  confidence: "medium",
  constraints: [{ kind: "experience", values: ["2.5", "5"], severity: "warning" }],
  strengths: [{ component: "role", code: "role_aligned", values: ["Engineer", "Backend Engineer"] }],
  gaps: [],
};
const unknown: MatchBreakdown = {
  ...match,
  components: { skills: null, role: null, salary: null, seniority: null, location: null },
  score: 0,
  strengths: [],
  skills: { matched: [], missing: ["SQL"], matchedSoft: [], missingSoft: ["English"] },
  constraints: [{ kind: "closed", values: [], severity: "blocker" }],
  confidence: "low",
};

beforeEach(() => setActiveLocale("en"));
afterEach(() => setActiveLocale(defaultLocale));

describe("profile matching evidence", () => {
  it("shows the actual weights, skills, languages, role and limits instead of a black-box percentage", () => {
    render(<MatchSection breakdown={match} hasProfile isLoading={false} isError={false} />);
    expect(screen.getByRole("img", { name: "67% match" })).toBeVisible();
    expect(screen.getByText("2 of 4 matched")).toBeVisible();
    expect(within(screen.getByRole("list", { name: "Soft skills and languages · matched" })).getByText("English")).toBeVisible();
    expect(within(screen.getByRole("list", { name: "Soft skills and languages · not in your profile" })).getByText("German")).toBeVisible();
    expect(screen.getByText(/2.5 yr.+not a stated employer requirement/)).toBeVisible();
    expect(screen.getByText(/Engineer, Backend Engineer/)).toBeVisible();
    fireEvent.click(screen.getByText(t("matchComponents")));
    expect(screen.getByText("Weight 40/60")).toBeVisible();
    expect(screen.getByText("Weight 20/60")).toBeVisible();
    expect(screen.getByText(/not a hiring probability/)).toBeVisible();
    expect(screen.getByText(/85%.*15%/)).toBeVisible();
  });

  it.each([null, 0])("does not show a false zero, diagnose gaps or hide blockers with insufficient data (score: %s)", (score) => {
    const noEvidence = { ...unknown, score };
    render(<><MatchScore breakdown={noEvidence} hasProfile />
      <MatchSection breakdown={noEvidence} hasProfile isLoading={false} isError={false} /></>);
    expect(screen.queryByRole("img")).not.toBeInTheDocument();
    expect(screen.queryByText("0%")).not.toBeInTheDocument();
    expect(screen.getByText(t("constraintClosed"))).toBeVisible();
    expect(screen.getByText("No shared data to score")).toBeVisible();
    expect(screen.getByText("SQL")).toBeVisible();
    expect(screen.queryByText("Not in your profile")).not.toBeInTheDocument();
  });

  it("preserves a real mismatch in rows, details, thresholds and comparisons", () => {
    const zero = {
      ...unknown, score: 0, components: { ...unknown.components, skills: 0 }, constraints: [],
    };
    render(<><MatchScore breakdown={zero} hasProfile />
      <MatchSection breakdown={zero} hasProfile isLoading={false} isError={false} /></>);
    expect(screen.getByRole("img", { name: "0% match" })).toHaveAttribute("data-level", "weak");
    expect(screen.getAllByLabelText("0% match")).toHaveLength(2);
    expect(screen.getByText("0 of 2 matched")).toBeVisible();
    expect(matchLevel(null)).toBe("none");
    const higher = { ...zero, score: 50, components: { ...zero.components, skills: 50 } };
    const unscored = { ...unknown, score: null, constraints: [] };
    expect(bestMatch([unscored, higher])).toBeNull();
    expect(bestMatch([unscored, higher, zero])).toBe(50);
  });

  it("states approximate experience in Russian and preserves salary differences smaller than $1k", () => {
    setActiveLocale("ru");
    expect(constraintLabel(match.constraints[0]!)).toContain("2,5");
    expect(constraintLabel(match.constraints[0]!)).toContain("не требование работодателя");
    setActiveLocale("en");
    expect(constraintLabel({ kind: "salary", severity: "info", values: ["99999", "100000"] })).toContain("$99,999");
  });

  it("only highlights comparable scores and rules out blocked or tied jobs", () => {
    const lower = { ...match, score: 45 };
    const blocked = { ...match, score: 98, constraints: unknown.constraints };
    const salaryOnly = { ...unknown, components: { ...unknown.components, salary: 100 }, score: 100, constraints: [] };
    expect(bestMatch([match, lower, blocked])).toBe(67);
    expect(bestMatch([match, match, lower])).toBeNull();
    expect(bestMatch([match, blocked, null])).toBeNull();
    expect(bestMatch([match, salaryOnly])).toBeNull();
    expect(bestMatch([match, unknown])).toBeNull();
  });
});
