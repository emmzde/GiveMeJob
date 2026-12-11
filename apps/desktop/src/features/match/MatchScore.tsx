import { TriangleAlert } from "lucide-react";

import { matchLevel } from "@/features/match/matchPresentation";
import type { MatchBreakdown } from "@/lib/match";
import { t, tf } from "@/lib/i18n";

export function MatchScore({
  breakdown,
  hasProfile,
  isLoading = false,
}: {
  breakdown: MatchBreakdown | undefined | null;
  hasProfile: boolean;
  isLoading?: boolean;
}) {
  if (!hasProfile) return <span className="match-score" data-level="none" aria-hidden="true" />;
  if (isLoading && !breakdown) return <span className="skeleton ml-auto block h-3 w-7" />;
  if (!breakdown) return <span className="match-score" data-level="none" aria-hidden="true">—</span>;
  const blockers = breakdown.constraints.filter((constraint) => constraint.severity === "blocker").length;
  return (
    <span
      aria-label={tf("matchScoreLabel", { score: breakdown.score })}
      className="match-score"
      data-level={matchLevel(breakdown.score)}
      title={blockers > 0 ? t("matchHasBlockers") : undefined}
    >
      {blockers > 0 ? <TriangleAlert aria-hidden="true" className="text-[var(--bad)]" /> : null}
      {breakdown.score}
    </span>
  );
}
