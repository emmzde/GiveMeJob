import { useQuery } from "@tanstack/react-query";
import { CircleAlert, CircleCheck, Star, UserRound } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { Button } from "@/components/ui/button";
import { CompanyAvatar } from "@/components/ui/company-avatar";
import { EmptyState } from "@/components/ui/controls";
import { CompareTray } from "@/features/compare/CompareTray";
import { freshnessDot } from "@/features/feed/freshness";
import {
  formatPostedDate, formatSalaryRange, formatSnapshotDate, normalizeJobTitle, normalizeSkillLabel,
} from "@/features/feed/jobPresentation";
import { formatSourceLabel, remoteModeLabels } from "@/features/feed/searchLabels";
import { JobDetail } from "@/features/job/components/JobDetail";
import { ResultSources, SourcesAction } from "@/features/insights/Evidence";
import { matchCopy } from "@/features/match/matchCopy";
import { matchLevel } from "@/features/match/matchPresentation";
import { careerApi, careerKeys } from "@/lib/career";
import type { Recommendation } from "@/lib/career";
import { formatNumber } from "@/lib/format";
import { t, tf } from "@/lib/i18n";
import { getProfile, profileQueryKey } from "@/lib/profile";

function RecommendationSummary({ item }: { item: Recommendation }) {
  const { job, score, matched, missing, blockers } = item;
  const dot = freshnessDot(job);
  const snapshot = formatSnapshotDate(item.snapshotAt ?? null);
  const unverified = !!snapshot || !job.status || job.status !== "active";
  const salary = formatSalaryRange(job);
  const title = normalizeJobTitle(job.title);
  const location = job.locationText?.trim();
  const mode = job.remoteMode && remoteModeLabels[job.remoteMode];
  const redundantLocation = mode && (location?.toLowerCase() === job.remoteMode || location?.toLowerCase() === mode.toLowerCase());
  return (
    <>
      <CompanyAvatar name={job.company} />
      <span className="job-row-main">
        <span className="job-row-title" title={title}>{title}</span>
        <span className="job-row-sub">
          <span>{job.company}</span>
          {location && !redundantLocation && <span>{location}</span>}
          {mode && <span>{mode}</span>}
          <span>{formatSourceLabel(job.source)}</span>
        </span>
        {unverified && (
          <span className="recommendation-freshness">
            {job.status === "closed" || !snapshot ? dot.label : tf("marketSnapshotShort", { date: snapshot })}
          </span>
        )}
        <span className="sr-only">
          {t("marketPlanEstimate")}
        </span>
      </span>
      <span className="recommendation-meta">
        <span
          className="score-number"
          data-level={matchLevel(score)}
          aria-label={score === null ? matchCopy().noData : tf("matchScoreLabel", { score })}
          title={score === null ? matchCopy().noData : undefined}
        >
          {score === null ? "—" : <>{score}<small>%</small></>}
        </span>
        {salary && <span className="tabular">{salary}</span>}
        <span className="job-row-posted" title={snapshot && job.status !== "closed" ? t("statusUnknown") : dot.label}>
          <span className={`dot ${unverified && job.status !== "closed" ? "dot-warn" : dot.tone}`} aria-hidden="true" />
          {formatPostedDate(job.postedAt) ?? t("unknown")}
        </span>
        {blockers > 0 && <span className="badge badge-bad">{tf("blockersCount", { count: blockers })}</span>}
      </span>
      {score !== null && matched.length + missing.length > 0 && (
        <span className="chips">
          {matched.slice(0, 6).map((skill) => (
            <span className="chip chip-good" key={skill} title={t("matchSkillsYouHave")}>
              <CircleCheck aria-hidden />
              <span>{normalizeSkillLabel(skill)}</span>
            </span>
          ))}
          {missing.slice(0, 3).map((skill) => (
            <span className="chip chip-missing" key={skill} title={t("matchSkillMissing")}>
              <CircleAlert aria-hidden />
              <span>{normalizeSkillLabel(skill)}</span>
            </span>
          ))}
        </span>
      )}
    </>
  );
}

export function ForYouScreen() {
  const profile = useQuery({ queryKey: profileQueryKey, queryFn: getProfile });
  const version = profile.data?.version ?? null;
  const recommendations = useQuery({
    queryKey: careerKeys.recommendations(version),
    queryFn: () => careerApi.recommendations(40),
    enabled: profile.data !== undefined && profile.data !== null,
  });
  const selectedId = useAppUiStore((state) => state.selectedId);
  const detailOpen = useAppUiStore((state) => state.detailOpen);
  const selectJob = useAppUiStore((state) => state.selectJob);
  const setScreen = useAppUiStore((state) => state.setScreen);
  const items = recommendations.data ?? [];
  // Search shares the highlighted job, but its selection must not cover this list
  // with a compact inspector before a recommendation has actually been opened.
  const [openedId, setOpenedId] = useState<typeof selectedId>(null);
  const selectedIndex = openedId && openedId === selectedId ? items.findIndex((item) => item.job.id === openedId) : -1;
  const results = useRef<HTMLUListElement>(null);

  useLayoutEffect(() => {
    if (selectedIndex < 0) return;
    const list = results.current;
    const row = list?.querySelector<HTMLButtonElement>('[aria-current="true"]');
    row?.scrollIntoView?.({ block: "nearest" });
    if (list?.contains(document.activeElement)) row?.focus({ preventScroll: true });
  }, [selectedIndex]);

  function selectAt(index: number) {
    const item = items[index];
    if (!item) return;
    setOpenedId(item.job.id);
    selectJob(item.job.id);
  }

  function focusAt(index: number) {
    results.current?.children[index]?.querySelector("button")?.focus();
  }

  const failed = profile.isError || recommendations.isError;
  return (
    <section aria-label={t("navForYou")} className="screen">
      <header className="screen-header recommendations-header">
        <h1 className="screen-title">{t("navForYou")}</h1>
        {items.length > 0 && <span className="screen-subtitle">{tf("forYouCount", { count: items.length })}</span>}
        {items[0]?.sampleSize === undefined && <span className="screen-actions faint">{t("forYouExplainer")}</span>}
      </header>
      {profile.isPending || (profile.data && recommendations.isPending) ? (
        <div className="grid gap-2 p-5" role="status" aria-label={t("loading")}>
          {Array.from({ length: 6 }, (_, index) => (
            <span className="skeleton h-16" key={index} />
          ))}
        </div>
      ) : failed ? (
        <EmptyState
          actions={
            <Button onClick={() => void (profile.isError ? profile.refetch() : recommendations.refetch())} size="sm">
              {t("retry")}
            </Button>
          }
          title={t("forYouFailed")}
        >
          {t("retryLater")}
        </EmptyState>
      ) : !profile.data ? (
        <EmptyState
          actions={
            <Button onClick={() => setScreen("profile")} variant="primary">
              {t("matchFillProfile")}
            </Button>
          }
          icon={<UserRound aria-hidden="true" />}
          title={t("forYouNoProfile")}
        >
          {t("forYouNoProfileHint")}
        </EmptyState>
      ) : items.length === 0 ? (
        <EmptyState icon={<Star aria-hidden="true" />} title={t("forYouEmpty")}
          actions={<><Button onClick={() => setScreen("profile")}>{t("editProfile")}</Button><SourcesAction /></>}>
          {t("forYouEmptyHint")} {t("marketNoJobsHint")}
        </EmptyState>
      ) : (
        <div className="jobs-layout" data-inspecting={detailOpen && selectedIndex >= 0}>
          <div className="jobs-main">
            <div className="jobs-results">
              <div className="feed">
                <div className="recommendation-scope flex flex-wrap items-baseline gap-x-4 gap-y-1">
                  {items[0]?.sampleSize !== undefined && (
                    <span>{items[0].sampleSize === 0 ? matchCopy().noData :
                      tf("marketRecommendationsScope", { count: formatNumber(items[0].sampleSize) })}</span>
                  )}
                  <ResultSources sources={items.map(({ job }) => job.source)} />
                </div>
                <ul aria-label={t("navForYou")} className="m-0 list-none p-0" ref={results}>
                  {items.map((item, index) => (
                    <li className="border-b border-[var(--line)]" key={item.job.id}>
                      <button
                        aria-current={selectedIndex === index ? "true" : undefined}
                        className="recommendation"
                        type="button"
                        onClick={() => selectAt(index)}
                        onKeyDown={(event) => {
                          if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
                          event.preventDefault();
                          const target = index + (event.key === "ArrowDown" ? 1 : -1);
                          if (detailOpen && selectedIndex >= 0) selectAt(target);
                          focusAt(target);
                        }}
                      >
                        <RecommendationSummary item={item} />
                      </button>
                    </li>
                  ))}
                </ul>
              </div>
              <CompareTray />
            </div>
          </div>
          <JobDetail
            active
            open={detailOpen && selectedIndex >= 0}
            jobId={selectedId}
            position={selectedIndex >= 0 ? { index: selectedIndex, total: items.length } : undefined}
            onPrevious={selectedIndex > 0 ? () => selectAt(selectedIndex - 1) : undefined}
            onNext={selectedIndex + 1 < items.length ? () => selectAt(selectedIndex + 1) : undefined}
            onClose={() => {
              setOpenedId(null);
              selectJob(null);
              requestAnimationFrame(() => focusAt(selectedIndex));
            }}
          />
        </div>
      )}
    </section>
  );
}
