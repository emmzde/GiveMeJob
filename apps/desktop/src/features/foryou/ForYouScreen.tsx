import { useQuery } from "@tanstack/react-query";
import { Star, UserRound } from "lucide-react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { Button } from "@/components/ui/button";
import { CompanyAvatar } from "@/components/ui/company-avatar";
import { EmptyState } from "@/components/ui/controls";
import { freshnessDot } from "@/features/feed/freshness";
import { formatSalaryRange, normalizeJobTitle, normalizeSkillLabel } from "@/features/feed/jobPresentation";
import { remoteModeLabels } from "@/features/feed/searchLabels";
import { JobDetail } from "@/features/job/components/JobDetail";
import { matchLevel } from "@/features/match/matchPresentation";
import { careerApi, careerKeys } from "@/lib/career";
import { formatAge } from "@/lib/format";
import { t, tf } from "@/lib/i18n";
import { getProfile, profileQueryKey } from "@/lib/profile";

export function ForYouScreen() {
  const profile = useQuery({ queryKey: profileQueryKey, queryFn: getProfile });
  const version = profile.data?.version ?? null;
  const recommendations = useQuery({
    queryKey: careerKeys.recommendations(version),
    queryFn: () => careerApi.recommendations(40),
    enabled: profile.data !== undefined && profile.data !== null,
  });
  const selectedId = useAppUiStore((state) => state.selectedId);
  const selectJob = useAppUiStore((state) => state.selectJob);
  const setScreen = useAppUiStore((state) => state.setScreen);
  const items = recommendations.data ?? [];
  const selectedInList = items.some((item) => item.job.id === selectedId);

  return (
    <section aria-label={t("navForYou")} className="screen">
      <header className="screen-header">
        <h1 className="screen-title">{t("navForYou")}</h1>
        {items.length ? <span className="screen-subtitle">{tf("forYouCount", { count: items.length })}</span> : null}
        <span className="screen-actions faint text-[12px]">{t("forYouExplainer")}</span>
      </header>
      {profile.isPending ? (
        <div className="grid gap-2 p-6">
          <span className="skeleton h-12" />
          <span className="skeleton h-12" />
        </div>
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
      ) : (
        <div className="jobs-layout">
          <div className="jobs-main">
            <div className="feed">
              {recommendations.isPending ? (
                <div className="grid gap-2 p-5" role="status" aria-label={t("loading")}>
                  {Array.from({ length: 6 }, (_, index) => (
                    <span className="skeleton h-14" key={index} />
                  ))}
                </div>
              ) : recommendations.isError ? (
                <EmptyState title={t("forYouFailed")}>{t("retryLater")}</EmptyState>
              ) : items.length === 0 ? (
                <EmptyState icon={<Star aria-hidden="true" />} title={t("forYouEmpty")}>
                  {t("forYouEmptyHint")}
                </EmptyState>
              ) : (
                <ul aria-label={t("navForYou")} className="m-0 list-none p-0">
                  {items.map((item) => {
                    const dot = freshnessDot(item.job);
                    return (
                      <li className="border-b border-[var(--line)]" key={item.job.id}>
                        <div
                          aria-current={selectedId === item.job.id ? "true" : undefined}
                          className="grid cursor-default grid-cols-[28px_minmax(0,1fr)_auto] items-start gap-3 px-5 py-3 hover:bg-[var(--hover)] aria-[current=true]:bg-[var(--selected)]"
                          onClick={() => selectJob(item.job.id)}
                          onKeyDown={(event) => {
                            if (event.key === "Enter") selectJob(item.job.id);
                          }}
                          role="button"
                          tabIndex={0}
                        >
                          <CompanyAvatar name={item.job.company} />
                          <div className="grid min-w-0 gap-1">
                            <span className="truncate text-[13px] font-medium">
                              {normalizeJobTitle(item.job.title)}
                            </span>
                            <span className="flex min-w-0 gap-2 text-[12px] text-[var(--text-secondary)]">
                              <span className="truncate">{item.job.company}</span>
                              <span className="faint truncate">{item.job.locationText}</span>
                              {item.job.remoteMode ? (
                                <span className="faint">{remoteModeLabels[item.job.remoteMode]}</span>
                              ) : null}
                            </span>
                            <div className="chips mt-1">
                              {item.matched.slice(0, 6).map((skill) => (
                                <span className="chip chip-good" key={skill}>
                                  <span>{normalizeSkillLabel(skill)}</span>
                                </span>
                              ))}
                              {item.missing.slice(0, 3).map((skill) => (
                                <span className="chip chip-missing" key={skill}>
                                  <span>{normalizeSkillLabel(skill)}</span>
                                </span>
                              ))}
                            </div>
                          </div>
                          <div className="grid justify-items-end gap-1.5 text-[12px]">
                            <span className="score-number text-[16px]" data-level={matchLevel(item.score)}>
                              {item.score}
                            </span>
                            <span className="text-[var(--text-secondary)] tabular">
                              {formatSalaryRange(item.job) ?? ""}
                            </span>
                            <span className="flex items-center gap-1.5 text-[var(--text-tertiary)]">
                              <span className={`dot ${dot.tone}`} aria-hidden="true" />
                              {formatAge(item.job.postedAt ?? item.job.firstSeenAt)}
                            </span>
                            {item.blockers > 0 ? (
                              <span className="badge badge-bad">{tf("blockersCount", { count: item.blockers })}</span>
                            ) : null}
                          </div>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>
          </div>
          {selectedInList ? (
            <JobDetail active jobId={selectedId} key={selectedId} onClose={() => selectJob(null)} />
          ) : null}
        </div>
      )}
    </section>
  );
}
