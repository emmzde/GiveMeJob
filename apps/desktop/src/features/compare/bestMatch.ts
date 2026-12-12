import { COMPONENTS, hasBlocker, hasEvidence, type ScoredMatch } from "@/features/match/matchPresentation";
import type { MatchBreakdown } from "@/lib/match";

// A salary-only 100% is not evidence of a better overall fit than a 92%
// based on five factors. Only award a badge for a unique, comparable winner.
export function bestMatch(scores: readonly (MatchBreakdown | null)[]): number | null {
  const eligible = scores.filter(
    (score): score is ScoredMatch => score !== null && hasEvidence(score) && !hasBlocker(score),
  );
  if (eligible.length < 2) return null;
  const masks = new Set(eligible.map((score) =>
    COMPONENTS.filter((name) => score.components[name] !== null).join(","),
  ));
  if (masks.size !== 1) return null;
  const highest = Math.max(...eligible.map((score) => score.score));
  return eligible.filter((score) => score.score === highest).length === 1 ? highest : null;
}
