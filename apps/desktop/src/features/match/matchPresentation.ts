import type { ConstraintKind, MatchBreakdown, MatchComponentName, MatchConstraint, MatchReason, MatchReasonCode } from "@/lib/match";
import { seniorityLabels, remoteModeLabels } from "@/features/feed/searchLabels";
import type { RemoteMode, Seniority } from "@/lib/catalog";
import { formatUsdYear } from "@/lib/format";
import { t, tf } from "@/lib/i18n";
import type { MessageKey } from "@/lib/i18n";

export type MatchLevel = "strong" | "medium" | "weak" | "none";

export function matchLevel(score: number | null | undefined): MatchLevel {
  if (score === null || score === undefined) return "none";
  if (score >= 72) return "strong";
  if (score >= 48) return "medium";
  return "weak";
}

const reasonKeys: Readonly<Record<MatchReasonCode, MessageKey>> = {
  skills_overlap: "matchReasonSkillsOverlap",
  skills_missing: "matchReasonSkillsMissing",
  role_aligned: "matchReasonRoleAligned",
  role_mismatch: "matchReasonRoleMismatch",
  seniority_aligned: "matchReasonSeniorityAligned",
  seniority_mismatch: "matchReasonSeniorityMismatch",
  location_aligned: "matchReasonLocationAligned",
  location_mismatch: "matchReasonLocationMismatch",
  salary_meets: "matchReasonSalaryMeets",
  salary_below: "matchReasonSalaryBelow",
};

export function matchReasonLabel(reason: MatchReason): string {
  return t(reasonKeys[reason.code]);
}

const componentKeys: Readonly<Record<MatchComponentName, MessageKey>> = {
  skills: "matchComponentSkills",
  role: "matchComponentRole",
  seniority: "matchComponentSeniority",
  location: "matchComponentLocation",
  salary: "matchComponentSalary",
};

export function componentLabel(component: MatchComponentName): string {
  return t(componentKeys[component]);
}

function joinValues(values: readonly string[]): string {
  return values
    .map((value) => {
      if (value in seniorityLabels) return seniorityLabels[value as Seniority];
      if (value in remoteModeLabels) return remoteModeLabels[value as RemoteMode];
      const numeric = Number(value);
      if (Number.isFinite(numeric) && numeric >= 1000) return formatUsdYear(numeric);
      return value;
    })
    .join(", ");
}

const constraintKeys: Readonly<Record<ConstraintKind, MessageKey>> = {
  work_mode: "constraintWorkMode",
  location: "constraintLocation",
  remote_region: "constraintRemoteRegion",
  salary: "constraintSalary",
  salary_unknown: "constraintSalaryUnknown",
  seniority: "constraintSeniority",
  experience: "constraintExperience",
  language: "constraintLanguage",
  closed: "constraintClosed",
  possibly_outdated: "constraintOutdated",
};

export function constraintLabel(constraint: MatchConstraint): string {
  return tf(constraintKeys[constraint.kind], { values: joinValues(constraint.values) });
}

export function confidenceLabel(breakdown: MatchBreakdown): string {
  return t(breakdown.confidence === "high" ? "confidenceHigh" : breakdown.confidence === "medium" ? "confidenceMedium" : "confidenceLow");
}
