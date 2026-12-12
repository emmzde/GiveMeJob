import { useQuery } from "@tanstack/react-query";
import { X } from "lucide-react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { SourceCredit } from "@/components/SourceCredit";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { CompanyAvatar } from "@/components/ui/company-avatar";
import { TrackButton } from "@/features/board/TrackButton";
import { stageLabel } from "@/features/board/stages";
import { freshnessDot, isExpiredListing } from "@/features/feed/freshness";
import { formatSalaryRange, normalizeJobTitle, normalizeSkillLabel } from "@/features/feed/jobPresentation";
import { employmentTypeLabels, remoteModeLabels, seniorityLabels } from "@/features/feed/searchLabels";
import { confidenceLabel, constraintLabel, hasBlocker, hasEvidence, matchLevel } from "@/features/match/matchPresentation";
import { matchCopy } from "@/features/match/matchCopy";
import "@/features/match/match-evidence.css";
import { bestMatch } from "./bestMatch";
import { careerApi, careerKeys } from "@/lib/career";
import type { ComparedJob } from "@/lib/career";
import { formatDate, formatUsdYear } from "@/lib/format";
import { t } from "@/lib/i18n";
import type { MessageKey } from "@/lib/i18n";

type Row = { label: MessageKey; render(item: ComparedJob, best: Best): React.ReactNode };
interface Best {
  salary: number | null;
  score: number | null;
}

function listedSalary({ job }: ComparedJob) {
  return job.salaryMin === null && job.salaryMax === null ? null : job.salaryUsdYear;
}

function comparisonSkills(item: ComparedJob, missing: boolean) {
  if (!item.breakdown) return "—";
  const { skills, components } = item.breakdown;
  if (!hasEvidence(item.breakdown) || components.skills === null) {
    return missing ? "—" : <span className="muted">{matchCopy().unknownSkills}</span>;
  }
  const items = missing
    ? [...skills.missing, ...skills.missingSoft]
    : [...skills.matched, ...skills.matchedSoft];
  if (!items.length) return "—";
  return (
    <div className="chips">
      {items.map((skill) => (
        <span className={missing ? "chip chip-missing" : "chip chip-good"} key={skill}>
          <span>{normalizeSkillLabel(skill)}</span>
        </span>
      ))}
    </div>
  );
}

const rows: Row[] = [
  { label: "company", render: (item) => item.job.company },
  {
    label: "source",
    render: ({ job }) => (
      <SourceCredit
        source={job.source}
        jobId={isExpiredListing(job) ? null : job.id}
        attribution={job.attribution}
      />
    ),
  },
  { label: "location", render: (item) => item.job.locationText || "—" },
  { label: "workMode", render: (item) => (item.job.remoteMode ? remoteModeLabels[item.job.remoteMode] : "—") },
  { label: "seniority", render: (item) => (item.job.seniority ? seniorityLabels[item.job.seniority] : "—") },
  {
    label: "employment",
    render: (item) => (item.job.employmentType ? employmentTypeLabels[item.job.employmentType] : "—"),
  },
  {
    label: "salary",
    render: (item, best) => {
      const usd = listedSalary(item);
      const alreadyAnnual = item.job.salaryCurrency?.toUpperCase() === "USD" && item.job.salaryPeriod === "year";
      return (
        <span className={!isExpiredListing(item.job) && usd !== null && usd === best.salary ? "compare-value-best" : undefined}>
          {formatSalaryRange(item.job) ?? t("salaryNotSpecified")}
          {usd !== null && !alreadyAnnual ? (
            <span className="faint block text-[13px]">
              ≈ {formatUsdYear(usd)} {t("perYearUsd")}
            </span>
          ) : null}
        </span>
      );
    },
  },
  {
    label: "matchTitle",
    render: ({ breakdown, job }, best) => {
      if (!breakdown) return <span className="faint">{t("matchNeedsProfileShort")}</span>;
      if (!hasEvidence(breakdown)) return <span className="muted">{matchCopy().noData}</span>;
      return (
        <>
          <span className="score-number text-[16px]" data-level={matchLevel(breakdown.score)}>
            {breakdown.score}%
            {!isExpiredListing(job) && !hasBlocker(breakdown) && breakdown.score === best.score && (
              <span className="badge badge-good ml-2 align-middle">{t("compareBest")}</span>
            )}
          </span>
          <span className="match-evidence-confidence">{confidenceLabel(breakdown)}</span>
        </>
      );
    },
  },
  { label: "matchSkillsYouHave", render: (item) => comparisonSkills(item, false) },
  { label: "matchSkillsMissing", render: (item) => comparisonSkills(item, true) },
  {
    label: "matchConstraints",
    render: (item) =>
      item.breakdown?.constraints.length ? (
        <ul className="m-0 grid list-none gap-1 p-0">
          {item.breakdown.constraints.map((constraint, index) => (
            <li className="constraint" data-severity={constraint.severity} key={index}>
              {constraintLabel(constraint)}
            </li>
          ))}
        </ul>
      ) : (
        "—"
      ),
  },
  {
    label: "posted",
    render: (item) => {
      const status = isExpiredListing(item.job) ? "closed" : (item.job.lifecycle?.status ?? item.job.status);
      const dot = freshnessDot({ status, postedAt: item.job.postedAt });
      return (
        <span className="inline-flex flex-wrap items-center gap-1.5" title={dot.label}>
          <span className={`dot ${dot.tone}`} aria-hidden="true" />
          {(status === "closed" || status === "stale") && <span>{dot.label}</span>}
          {formatDate(item.job.postedAt) ?? "—"}
        </span>
      );
    },
  },
  {
    label: "applicationStage",
    render: (item) => (item.application ? stageLabel(item.application.stage) : t("notTracked")),
  },
];

export function CompareDialog() {
  const compareIds = useAppUiStore((state) => state.compareIds);
  const setCompareOpen = useAppUiStore((state) => state.setCompareOpen);
  const toggleCompare = useAppUiStore((state) => state.toggleCompare);
  const enough = compareIds.length >= 2;
  const comparison = useQuery({
    queryKey: careerKeys.compare(compareIds),
    queryFn: () => careerApi.compareJobs(compareIds),
    enabled: enough,
    staleTime: 0,
  });
  const items = comparison.data ?? [];
  const candidates = items.filter(({ job }) => !isExpiredListing(job));
  const salaries = candidates.map(listedSalary).filter((value): value is number => value !== null);
  const best: Best = {
    salary: new Set(salaries).size > 1 ? Math.max(...salaries) : null,
    score: bestMatch(candidates.map((item) => item.breakdown)),
  };

  return (
    <Dialog onClose={() => setCompareOpen(false)} open title={t("comparison")} wide className="comparison">
      {!enough ? (
        <p>{t("compareNeedTwo")}</p>
      ) : comparison.isPending ? (
        <div className="grid gap-2" role="status">
          <span className="skeleton h-8" />
          <span className="skeleton h-40" />
        </div>
      ) : comparison.isError ? (
        <div className="callout callout-bad">
          {t("compareFailed")}
          <Button onClick={() => void comparison.refetch()} size="sm">{t("retry")}</Button>
        </div>
      ) : (
        <table className="table" aria-label={t("comparison")} style={{ minWidth: 168 + items.length * 252 }}>
          {items.some((item) => item.breakdown && hasEvidence(item.breakdown)) && (
            <caption className="match-evidence-note text-left">{matchCopy().comparisonNote}</caption>
          )}
          <thead>
            <tr>
              <th className="w-40" />
              {items.map((item) => (
                <th className="align-top" key={item.job.id} scope="col">
                  <div className="grid gap-1.5 py-2 text-[var(--text)]">
                    <span className="flex items-start gap-2">
                      <CompanyAvatar name={item.job.company} />
                      <span className="compare-name">
                        {normalizeJobTitle(item.job.title)}
                      </span>
                      <Button
                        aria-label={t("compareRemove")}
                        title={`${t("compareRemove")}: ${item.job.company}`}
                        icon
                        onClick={() => toggleCompare(item.job.id)}
                        size="sm"
                        variant="ghost"
                      >
                        <X aria-hidden="true" />
                      </Button>
                    </span>
                    <span>
                      <TrackButton jobId={item.job.id} />
                    </span>
                  </div>
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row.label}>
                <th scope="row">
                  {row.label === "matchSkillsMissing" ? matchCopy().notInProfile : t(row.label)}
                </th>
                {items.map((item) => (
                  <td key={item.job.id}>{row.render(item, best)}</td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Dialog>
  );
}
