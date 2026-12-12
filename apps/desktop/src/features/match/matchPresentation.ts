import type { ConstraintKind, MatchBreakdown, MatchComponentName, MatchConstraint, MatchReason, MatchReasonCode } from "@/lib/match";
import { seniorityLabels, remoteModeLabels } from "@/features/feed/searchLabels";
import type { RemoteMode, Seniority } from "@/lib/catalog";
import { getLocaleTag, t, tf } from "@/lib/i18n";
import { matchCopy } from "./matchCopy";
import type { MessageKey } from "@/lib/i18n";

// Mirrors compute_match. Unknown factors carry no weight, not a zero rating.
export const COMPONENTS = ["skills", "role", "seniority", "location", "salary"] as const;
export const WEIGHTS = { skills: 40, role: 20, seniority: 15, location: 15, salary: 10 } as const;

export function activeWeight({ components }: MatchBreakdown): number {
  return COMPONENTS.reduce((sum, key) => sum + (components[key] === null ? 0 : WEIGHTS[key]), 0);
}

export type ScoredMatch = MatchBreakdown & { score: number };

export function hasEvidence(breakdown: MatchBreakdown): breakdown is ScoredMatch {
  return breakdown.score !== null && COMPONENTS.some((key) => breakdown.components[key] !== null);
}

export function hasBlocker(breakdown: MatchBreakdown): boolean {
  return breakdown.constraints.some((item) => item.severity === "blocker");
}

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
  const label = t(reasonKeys[reason.code]);
  const details = reason.component === "salary" ? salaryLabel(reason.values) : joinValues(reason.values);
  return !details || reason.component === "skills" ? label : `${label} · ${details}`;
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
      if (Object.hasOwn(seniorityLabels, value)) return seniorityLabels[value as Seniority];
      if (Object.hasOwn(remoteModeLabels, value)) return remoteModeLabels[value as RemoteMode];
      return value;
    })
    .join(", ");
}

function salaryLabel(values: readonly string[]): string {
  if (values.length !== 2 || !values.every((value) => Number.isFinite(Number(value)))) return "";
  const money = new Intl.NumberFormat(getLocaleTag(), {
    style: "currency", currency: "USD", maximumFractionDigits: 0,
  });
  return matchCopy().salary(money.format(Number(values[0])), money.format(Number(values[1])));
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
  const words = matchCopy();
  const { kind, values } = constraint;
  if (kind === "experience" && values.length === 2 && values.every((value) => Number.isFinite(Number(value)))) {
    const formatter = new Intl.NumberFormat(getLocaleTag());
    return words.experience(formatter.format(Number(values[0])), formatter.format(Number(values[1])));
  }
  if (kind === "remote_region") return `${words.checkRegion}: ${values.join(", ")}`;
  if (kind === "language") return `${words.missingLanguage}: ${values.join(", ")}`;
  if (kind === "salary_unknown") return words.noSalary;
  const details = kind === "salary" ? salaryLabel(values) : joinValues(values);
  return tf(constraintKeys[kind], { values: details });
}

export function confidenceLabel(breakdown: MatchBreakdown): string {
  const count = COMPONENTS.filter((key) => breakdown.components[key] !== null).length;
  return `${matchCopy().evidence[breakdown.confidence]} · ${count}/${COMPONENTS.length}`;
}
