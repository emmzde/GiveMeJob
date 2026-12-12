import { CircleAlert, CircleCheck, Info, OctagonX, TriangleAlert } from "lucide-react";

import { useAppUiStore } from "@/app/store/appUiStore";
import {
  COMPONENTS,
  WEIGHTS,
  activeWeight,
  componentLabel,
  confidenceLabel,
  constraintLabel,
  hasEvidence,
  matchLevel,
  matchReasonLabel,
} from "@/features/match/matchPresentation";
import { normalizeSkillLabel } from "@/features/feed/jobPresentation";
import type { MatchBreakdown } from "@/lib/match";
import { matchCopy } from "./matchCopy";
import "./match-evidence.css";
import { t, tf } from "@/lib/i18n";

function SkillGroup({ skills, label, missing = false, unscored = false }: {
  skills: string[];
  label: string;
  missing?: boolean;
  unscored?: boolean;
}) {
  if (!skills.length) return null;
  return (
    <div className="skill-group">
      <h4>{label} <span className="tabular">{skills.length}</span></h4>
      <div aria-label={label} className="chips" role="list">
        {skills.map((skill) => (
          <span
            className={unscored ? "chip" : missing ? "chip chip-missing" : "chip chip-good"}
            key={skill}
            role="listitem"
            title={missing ? t("matchSkillMissing") : undefined}
          >
            {unscored ? null : missing ? <CircleAlert aria-hidden="true" /> : <CircleCheck aria-hidden="true" />}
            <span>{normalizeSkillLabel(skill)}</span>
          </span>
        ))}
      </div>
    </div>
  );
}

export function MatchSection({
  breakdown,
  lifecycleStatus,
  hasProfile,
  isLoading,
  isError,
}: {
  breakdown: MatchBreakdown | null | undefined;
  lifecycleStatus?: string;
  hasProfile: boolean;
  isLoading: boolean;
  isError: boolean;
}) {
  const setScreen = useAppUiStore((state) => state.setScreen);
  if (!hasProfile && !isError && !isLoading) {
    return (
      <section aria-label={t("matchTitle")} className="detail-section" data-jump="match" tabIndex={-1}>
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
      <section aria-busy="true" aria-label={t("matchTitle")} className="detail-section" data-jump="match" tabIndex={-1}>
        <h3>{t("matchTitle")}</h3>
        <span className="skeleton h-6" />
        <span className="skeleton h-16" />
      </section>
    );
  }
  if (isError || !breakdown) {
    return (
      <section aria-label={t("matchTitle")} className="detail-section" data-jump="match" tabIndex={-1}>
        <h3>{t("matchTitle")}</h3>
        <p className="m-0 text-[var(--text-secondary)]">{t(isError ? "matchError" : "matchUnavailable")}</p>
      </section>
    );
  }
  const words = matchCopy();
  const measured = hasEvidence(breakdown);
  const totalWeight = activeWeight(breakdown);
  const level = matchLevel(breakdown.score);
  const { skills } = breakdown;
  const hasSkillEvidence = measured && breakdown.components.skills !== null;
  const otherCount = skills.matchedSoft.length + skills.missingSoft.length;
  const hardCount = skills.matched.length + skills.missing.length;
  const constraints = breakdown.constraints.filter(
    ({ kind }) =>
      !(kind === "possibly_outdated" && lifecycleStatus === "stale") &&
      !(kind === "closed" && lifecycleStatus === "closed"),
  );
  const reasons = (items: MatchBreakdown["gaps"]) => items.filter(
    (reason) => measured && breakdown.components[reason.component] !== null && reason.component !== "skills" &&
      !(reason.component === "salary" && constraints.some(({ kind }) => kind === "salary")),
  );
  const strengths = reasons(breakdown.strengths);
  const gaps = reasons(breakdown.gaps);
  return (
    <section aria-label={t("matchTitle")} className="detail-section" data-jump="match" tabIndex={-1}>
      <div className="match-summary">
        {measured && (
          <div
            className="match-gauge"
            data-level={level}
            aria-label={tf("matchScoreLabel", { score: breakdown.score })}
            role="img"
          >
            <svg viewBox="0 0 72 72" aria-hidden>
              <circle cx="36" cy="36" r="32" />
              <circle cx="36" cy="36" r="32" pathLength="100" strokeDasharray={`${breakdown.score} 100`} />
            </svg>
            <span>
              {breakdown.score}
              <small>%</small>
            </span>
          </div>
        )}
        <div>
          <h3>{t("matchTitle")}</h3>
          <p className="muted">{measured ? confidenceLabel(breakdown) : words.noData}</p>
          {!measured && (
            <button className="link-button" onClick={() => setScreen("profile")} type="button">
              {t("openProfileForMatch")}
            </button>
          )}
          {hasSkillEvidence && hardCount + otherCount > 0 && (
            <p className="faint">
              {tf("matchSkillsSummary", {
                matched: skills.matched.length + skills.matchedSoft.length,
                total: hardCount + otherCount,
              })}
            </p>
          )}
        </div>
      </div>
      {constraints.length > 0 ? (
        <ul aria-label={t("matchConstraints")} className="m-0 grid list-none gap-1.5 p-0">
          {constraints.map((constraint, index) => (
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
      {hasSkillEvidence ? (
        <>
          <SkillGroup skills={skills.matched} label={t("matchSkillsYouHave")} />
          <SkillGroup skills={skills.missing} label={words.notInProfile} missing />
          <SkillGroup skills={skills.matchedSoft} label={words.otherMatched} />
          <SkillGroup skills={skills.missingSoft} label={words.otherMissing} missing />
        </>
      ) : (
        <SkillGroup
          skills={[...skills.matched, ...skills.missing, ...skills.matchedSoft, ...skills.missingSoft]}
          label={words.unscored}
          unscored
        />
      )}
      {measured && (
        <details className="score-details match-evidence">
          <summary>{t("matchComponents")}</summary>
          <div className="component-grid" aria-label={t("matchComponents")}>
            {COMPONENTS.map((component) => {
              const value = breakdown.components[component];
              return (
                <div className="contents" key={component}>
                  <span className="label">
                    {componentLabel(component)}
                    {value !== null && <small>{words.weight} {WEIGHTS[component]}/{totalWeight}</small>}
                  </span>
                  <div className="meter" data-level={matchLevel(value)}>
                    <span style={{ width: `${value ?? 0}%` }} />
                  </div>
                  <span className="value">{value === null ? "—" : `${value}%`}</span>
                </div>
              );
            })}
          </div>
          <p>{words.method}</p>
          {hasSkillEvidence && hardCount > 0 && otherCount > 0 && <p>{words.split}</p>}
        </details>
      )}
      {strengths.length + gaps.length > 0 ? (
        <ul className="match-reasons m-0 grid list-none gap-2 p-0">
          {strengths.map((reason, index) => (
            <li className="flex gap-2 text-[var(--text)]" key={`s-${index}`}>
              <CircleCheck aria-hidden="true" className="mt-0.5 size-3.5 flex-none text-[var(--good)]" />
              {matchReasonLabel(reason)}
            </li>
          ))}
          {gaps.map((reason, index) => (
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
