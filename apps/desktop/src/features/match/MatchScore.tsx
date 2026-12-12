import { TriangleAlert } from "lucide-react";

import { confidenceLabel, hasBlocker, hasEvidence, matchLevel } from "@/features/match/matchPresentation";
import { matchCopy } from "./matchCopy";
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
  if (isLoading && !breakdown) return <span className="match-score skeleton ml-auto h-3.5 w-12" />;
  if (!breakdown)
    return (
      <span className="match-score" data-level="none" aria-hidden="true">
        —
      </span>
    );
  const blocked = hasBlocker(breakdown);
  const measured = hasEvidence(breakdown);
  const score = measured ? tf("matchScoreLabel", { score: breakdown.score }) : matchCopy().noData;
  const label = blocked ? `${score} · ${t("matchHasBlockers")}` : score;
  return (
    <span
      aria-label={label}
      className="match-score"
      data-level={matchLevel(measured ? breakdown.score : null)}
      title={measured ? `${label} · ${confidenceLabel(breakdown)}` : label}
    >
      {blocked ? (
        <TriangleAlert aria-hidden="true" className="text-[var(--bad)]" />
      ) : measured ? (
        <svg className="mini-score" viewBox="0 0 20 20" aria-hidden="true">
          <circle cx="10" cy="10" r="7.5" />
          <circle cx="10" cy="10" r="7.5" pathLength="100" strokeDasharray={`${breakdown.score} 100`} />
        </svg>
      ) : null}
      {measured ? `${breakdown.score}%` : "—"}
    </span>
  );
}
