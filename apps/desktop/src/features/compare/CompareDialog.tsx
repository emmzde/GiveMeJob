import { useQuery } from "@tanstack/react-query";
import { X } from "lucide-react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { TrackButton } from "@/features/board/TrackButton";
import { stageLabel } from "@/features/board/stages";
import { freshnessDot } from "@/features/feed/freshness";
import { formatSalaryRange, normalizeJobTitle, normalizeSkillLabel } from "@/features/feed/jobPresentation";
import { employmentTypeLabels, remoteModeLabels, seniorityLabels } from "@/features/feed/searchLabels";
import { constraintLabel, matchLevel } from "@/features/match/matchPresentation";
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

const rows: Row[] = [
  { label: "company", render: (item) => item.job.company },
  { label: "location", render: (item) => item.job.locationText || "—" },
  { label: "workMode", render: (item) => (item.job.remoteMode ? remoteModeLabels[item.job.remoteMode] : "—") },
  { label: "seniority", render: (item) => (item.job.seniority ? seniorityLabels[item.job.seniority] : "—") },
  {
    label: "employment",
    render: (item) => (item.job.employmentType ? employmentTypeLabels[item.job.employmentType] : "—"),
  },
  {
    label: "salary",
    render: (item, best) => (
      <span
        className={
          item.job.salaryUsdYear !== null && item.job.salaryUsdYear === best.salary ? "text-[var(--good)]" : undefined
        }
      >
        {formatSalaryRange(item.job) ?? t("salaryNotSpecified")}
        {item.job.salaryUsdYear ? (
          <span className="faint block text-[11.5px]">
            ≈ {formatUsdYear(item.job.salaryUsdYear)} {t("perYearUsd")}
          </span>
        ) : null}
      </span>
    ),
  },
  {
    label: "matchTitle",
    render: (item, best) =>
      item.breakdown ? (
        <span className="score-number text-[16px]" data-level={matchLevel(item.breakdown.score)}>
          {item.breakdown.score}
          {item.breakdown.score === best.score ? (
            <span className="badge badge-good ml-2 align-middle">{t("compareBest")}</span>
          ) : null}
        </span>
      ) : (
        <span className="faint">{t("matchNeedsProfileShort")}</span>
      ),
  },
  {
    label: "matchSkillsYouHave",
    render: (item) =>
      item.breakdown?.skills.matched.length ? (
        <div className="chips">
          {item.breakdown.skills.matched.map((skill) => (
            <span className="chip chip-good" key={skill}>
              <span>{normalizeSkillLabel(skill)}</span>
            </span>
          ))}
        </div>
      ) : (
        "—"
      ),
  },
  {
    label: "matchSkillsMissing",
    render: (item) =>
      item.breakdown?.skills.missing.length ? (
        <div className="chips">
          {item.breakdown.skills.missing.map((skill) => (
            <span className="chip chip-missing" key={skill}>
              <span>{normalizeSkillLabel(skill)}</span>
            </span>
          ))}
        </div>
      ) : (
        "—"
      ),
  },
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
      const dot = freshnessDot({ status: item.job.lifecycle?.status, postedAt: item.job.postedAt });
      return (
        <span className="inline-flex items-center gap-1.5">
          <span className={`dot ${dot.tone}`} aria-hidden="true" />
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
  const salaries = items.map((item) => item.job.salaryUsdYear).filter((value): value is number => value !== null);
  const scores = items.map((item) => item.breakdown?.score).filter((value): value is number => value !== undefined);
  const best: Best = {
    salary: salaries.length > 1 ? Math.max(...salaries) : null,
    score: scores.length > 1 ? Math.max(...scores) : null,
  };

  return (
    <Dialog onClose={() => setCompareOpen(false)} open title={t("comparison")} wide>
      {!enough ? (
        <p>{t("compareNeedTwo")}</p>
      ) : comparison.isPending ? (
        <div className="grid gap-2" role="status">
          <span className="skeleton h-8" />
          <span className="skeleton h-40" />
        </div>
      ) : comparison.isError ? (
        <p className="callout callout-bad">{t("compareFailed")}</p>
      ) : (
        <div className="overflow-x-auto">
          <table className="table min-w-[720px] [&_td]:h-auto [&_td]:py-2 [&_td]:align-top">
            <thead>
              <tr>
                <th className="w-40" />
                {items.map((item) => (
                  <th className="align-top" key={item.job.id} scope="col">
                    <div className="grid gap-1.5 py-2 text-[var(--text)]">
                      <span className="flex items-start gap-2">
                        <span className="flex-1 text-[13px] font-semibold leading-snug whitespace-normal">
                          {normalizeJobTitle(item.job.title)}
                        </span>
                        <Button
                          aria-label={t("compareRemove")}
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
                  <th className="text-[12px] font-medium" scope="row">
                    {t(row.label)}
                  </th>
                  {items.map((item) => (
                    <td key={item.job.id}>{row.render(item, best)}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Dialog>
  );
}
