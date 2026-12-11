import { CircleAlert, CircleCheck, Info, OctagonX, TriangleAlert } from "lucide-react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { componentLabel, confidenceLabel, constraintLabel, matchLevel, matchReasonLabel } from "@/features/match/matchPresentation";
import { normalizeSkillLabel } from "@/features/feed/jobPresentation";
import type { MatchBreakdown, MatchComponentName } from "@/lib/match";
import { t, tf } from "@/lib/i18n";

const COMPONENTS: MatchComponentName[] = ["skills", "role", "seniority", "location", "salary"];

export function MatchSection({
  breakdown,
  hasProfile,
  isLoading,
  isError,
}: {
  breakdown: MatchBreakdown | null | undefined;
  hasProfile: boolean;
  isLoading: boolean;
  isError: boolean;
}) {
  const setScreen = useAppUiStore((state) => state.setScreen);
  if (!hasProfile) {
    return (
      <section aria-label={t("matchTitle")} className="detail-section">
        <h3>{t("matchTitle")}</h3>
        <div className="callout">
          <Info aria-hidden="true" />
          <span>
            {t("matchNeedsProfile")}{" "}
            <button className="link-button" onClick={() => setScreen("profile")} type="button">
              {t("matchFillProfile")}
            </button>
          </span>
        </div>
      </section>
    );
  }
  if (isLoading && !breakdown) {
    return (
      <section aria-busy="true" aria-label={t("matchTitle")} className="detail-section">
        <h3>{t("matchTitle")}</h3>
        <span className="skeleton h-6" />
        <span className="skeleton h-16" />
      </section>
    );
  }
  if (isError || !breakdown) {
    return (
      <section aria-label={t("matchTitle")} className="detail-section">
        <h3>{t("matchTitle")}</h3>
        <p className="m-0 text-[12.5px] text-[var(--text-secondary)]">{t("matchUnavailable")}</p>
      </section>
    );
  }
  const level = matchLevel(breakdown.score);
  const { skills } = breakdown;
  return (
    <section aria-label={t("matchTitle")} className="detail-section">
      <h3>
        {t("matchTitle")} <span className="faint">· {confidenceLabel(breakdown)}</span>
      </h3>
      <div className="flex items-center gap-3">
        <span className="score-number" data-level={level}>
          {breakdown.score}
          <span className="text-[13px] font-normal text-[var(--text-tertiary)]">/100</span>
        </span>
        <div className="meter flex-1" data-level={level}>
          <span style={{ width: `${breakdown.score}%` }} />
        </div>
      </div>
      {breakdown.constraints.length > 0 ? (
        <ul aria-label={t("matchConstraints")} className="m-0 grid list-none gap-1.5 p-0">
          {breakdown.constraints.map((constraint, index) => (
            <li className="constraint" data-severity={constraint.severity} key={`${constraint.kind}-${index}`}>
              {constraint.severity === "blocker" ? (
                <OctagonX aria-hidden="true" />
              ) : constraint.severity === "warning" ? (
                <TriangleAlert aria-hidden="true" />
              ) : (
                <Info aria-hidden="true" />
              )}
              <span>{constraintLabel(constraint)}</span>
            </li>
          ))}
        </ul>
      ) : null}
      {skills.matched.length + skills.missing.length > 0 ? (
        <div className="grid gap-2">
          <div className="text-[12px] text-[var(--text-secondary)]">
            {tf("matchSkillsSummary", { matched: skills.matched.length, total: skills.matched.length + skills.missing.length })}
          </div>
          <div aria-label={t("matchSkillsYouHave")} className="chips" role="list">
            {skills.matched.map((skill) => (
              <span className="chip chip-good" key={skill} role="listitem">
                <CircleCheck aria-hidden="true" />
                <span>{normalizeSkillLabel(skill)}</span>
              </span>
            ))}
            {skills.missing.map((skill) => (
              <span className="chip chip-missing" key={skill} role="listitem" title={t("matchSkillMissing")}>
                <CircleAlert aria-hidden="true" />
                <span>{normalizeSkillLabel(skill)}</span>
              </span>
            ))}
          </div>
          {skills.matchedSoft.length + skills.missingSoft.length > 0 ? (
            <div className="text-[12px] text-[var(--text-tertiary)]">
              {t("matchSoftSkills")}: {[...skills.matchedSoft, ...skills.missingSoft].map(normalizeSkillLabel).join(", ")}
            </div>
          ) : null}
        </div>
      ) : null}
      <div className="component-grid" aria-label={t("matchComponents")}>
        {COMPONENTS.map((component) => {
          const value = breakdown.components[component];
          return (
            <div className="contents" key={component}>
              <span className="label">{componentLabel(component)}</span>
              <div className="meter" data-level={matchLevel(value)}>
                <span style={{ width: `${value ?? 0}%` }} />
              </div>
              <span className="value">{value ?? "—"}</span>
            </div>
          );
        })}
      </div>
      {breakdown.strengths.length + breakdown.gaps.length > 0 ? (
        <ul className="m-0 grid list-none gap-1 p-0 text-[12.5px]">
          {breakdown.strengths.map((reason, index) => (
            <li className="flex gap-2 text-[var(--text)]" key={`s-${index}`}>
              <CircleCheck aria-hidden="true" className="mt-0.5 size-3.5 flex-none text-[var(--good)]" />
              {matchReasonLabel(reason)}
            </li>
          ))}
          {breakdown.gaps.map((reason, index) => (
            <li className="flex gap-2 text-[var(--text-secondary)]" key={`g-${index}`}>
              <CircleAlert aria-hidden="true" className="mt-0.5 size-3.5 flex-none text-[var(--warn)]" />
              {matchReasonLabel(reason)}
            </li>
          ))}
        </ul>
      ) : null}
    </section>
  );
}
