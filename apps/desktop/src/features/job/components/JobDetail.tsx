import { useMutation } from "@tanstack/react-query";
import { Columns3, ExternalLink, FileText, Mail, MessagesSquare, X } from "lucide-react";
import { useEffect } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { MAX_COMPARE } from "@/app/store/appUiStore";
import { toast } from "@/app/store/toastStore";
import { Button } from "@/components/ui/button";
import { CompanyAvatar } from "@/components/ui/company-avatar";
import { EmptyState } from "@/components/ui/controls";
import { TrackButton } from "@/features/board/TrackButton";
import { freshnessDot } from "@/features/feed/freshness";
import { formatSalaryRange, normalizeJobTitle, normalizeSkillLabel } from "@/features/feed/jobPresentation";
import {
  employmentTypeLabels,
  formatSourceLabel,
  remoteModeLabels,
  seniorityLabels,
} from "@/features/feed/searchLabels";
import { JobDescription } from "@/features/job/components/JobDescription";
import { useJobDetail } from "@/features/job/hooks/useJobDetail";
import { MatchSection } from "@/features/match/MatchSection";
import { useJobMatch } from "@/features/match/hooks";
import { openOriginalJob } from "@/lib/catalog";
import type { JobDetail as JobDetailData, JobId, JobSummary } from "@/lib/catalog";
import { formatDate, formatRelative, formatUsdYear } from "@/lib/format";
import { t } from "@/lib/i18n";
import { isEditableTarget } from "@/lib/keyboard";

function Lifecycle({ job }: { job: JobDetailData }) {
  const lifecycle = job.lifecycle;
  const dot = freshnessDot({ status: lifecycle?.status, postedAt: job.postedAt });
  return (
    <dl className="kv">
      <dt>{t("vacancyStatus")}</dt>
      <dd className="flex items-center gap-1.5">
        <span className={`dot ${dot.tone}`} aria-hidden="true" />
        {dot.label}
      </dd>
      <dt>{t("posted")}</dt>
      <dd>{formatDate(job.postedAt) ?? t("unknown")}</dd>
      {lifecycle ? (
        <>
          <dt>{t("firstSeen")}</dt>
          <dd>{formatDate(lifecycle.firstSeenAt)}</dd>
          <dt>{t("lastConfirmed")}</dt>
          <dd>
            {lifecycle.lastSeenAt
              ? (formatRelative(lifecycle.lastSeenAt) ?? formatDate(lifecycle.lastSeenAt))
              : lifecycle.origin === "seed"
                ? t("confirmedBySnapshot")
                : t("unknown")}
          </dd>
          {lifecycle.closedAt ? (
            <>
              <dt>{t("closedOn")}</dt>
              <dd>{formatDate(lifecycle.closedAt)}</dd>
            </>
          ) : null}
        </>
      ) : null}
      <dt>{t("source")}</dt>
      <dd>
        {formatSourceLabel(job.source)}
        <span className="faint"> · {job.attribution}</span>
        {lifecycle?.sourceSyncedAt ? (
          <span className="faint">
            {" "}
            · {t("sourceSynced")} {formatRelative(lifecycle.sourceSyncedAt)}
          </span>
        ) : null}
      </dd>
      {lifecycle && lifecycle.alsoPostedOn.length > 0 ? (
        <>
          <dt>{t("alsoPostedOn")}</dt>
          <dd>{lifecycle.alsoPostedOn.map((link) => formatSourceLabel(link.source)).join(", ")}</dd>
        </>
      ) : null}
    </dl>
  );
}

export function JobDetail({ jobId, onClose, active }: { jobId: JobId | null; onClose(): void; active: boolean }) {
  const detail = useJobDetail(jobId);
  const match = useJobMatch(jobId);
  const compareIds = useAppUiStore((state) => state.compareIds);
  const toggleCompare = useAppUiStore((state) => state.toggleCompare);
  const openStudio = useAppUiStore((state) => state.openStudio);
  const openOriginal = useMutation({
    mutationFn: (id: JobId) => openOriginalJob(id),
    onError: () => toast(t("openOriginalError"), { tone: "bad" }),
  });
  const compared = jobId !== null && compareIds.includes(jobId);

  useEffect(() => {
    if (!active || jobId === null) return;
    const id = jobId;
    function onKey(event: KeyboardEvent): void {
      if (event.ctrlKey || event.altKey || event.metaKey || isEditableTarget(event.target)) return;
      if (document.querySelector('[role="dialog"][aria-modal="true"], [role="menu"]')) return;
      const key = event.key.toLocaleLowerCase("en-US");
      if (key === "o") {
        event.preventDefault();
        openOriginal.mutate(id);
      } else if (key === "c") {
        event.preventDefault();
        toggleCompare(id);
      } else if (key === "escape") {
        onClose();
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, jobId, onClose, openOriginal, toggleCompare]);

  if (jobId === null) {
    return (
      <aside aria-label={t("jobDetails")} className="jobs-detail">
        <EmptyState icon={<FileText aria-hidden="true" />} title={t("detailEmptyTitle")}>
          {t("detailEmptyHint")}
        </EmptyState>
      </aside>
    );
  }

  const job = detail.data;
  const salary = job ? formatSalaryRange(job) : null;

  return (
    <aside aria-label={t("jobDetails")} className="jobs-detail">
      <div className="detail-scroll">
        {detail.isPending ? (
          <div className="grid gap-3 p-5" role="status" aria-label={t("detailLoading")}>
            <span className="skeleton h-6 w-3/4" />
            <span className="skeleton h-4 w-1/3" />
            <span className="skeleton h-24" />
          </div>
        ) : detail.isError || !job ? (
          <EmptyState
            actions={
              <Button onClick={() => void detail.refetch()} size="sm">
                {t("retry")}
              </Button>
            }
            title={t("detailError")}
          >
            {t("detailErrorHint")}
          </EmptyState>
        ) : (
          <>
            <header className="detail-head">
              <div className="detail-titleline">
                <CompanyAvatar name={job.company} size="lg" />
                <div className="grid min-w-0 flex-1 gap-1">
                  <h2 className="detail-title">{normalizeJobTitle(job.title)}</h2>
                  <span className="detail-company">
                    {job.company}
                    {job.locationText ? <span className="faint"> · {job.locationText}</span> : null}
                  </span>
                </div>
                <Button aria-label={t("closeDetails")} icon onClick={onClose} size="sm" variant="ghost">
                  <X aria-hidden="true" />
                </Button>
              </div>
              {job.lifecycle?.status === "closed" ? (
                <div className="callout callout-bad">
                  <span>{t("jobClosedNotice")}</span>
                </div>
              ) : job.lifecycle?.status === "stale" ? (
                <div className="callout callout-warn">
                  <span>{t("jobStaleNotice")}</span>
                </div>
              ) : null}
              <div className="detail-actions">
                <TrackButton jobId={job.id} />
                <Button
                  aria-keyshortcuts="O"
                  disabled={openOriginal.isPending}
                  onClick={() => openOriginal.mutate(job.id)}
                >
                  <ExternalLink aria-hidden="true" />
                  {openOriginal.isPending ? t("openingOriginal") : t("openOriginal")}
                </Button>
                <Button
                  aria-keyshortcuts="C"
                  aria-pressed={compared}
                  data-pressed={compared}
                  disabled={!compared && compareIds.length >= MAX_COMPARE}
                  onClick={() => toggleCompare(job.id)}
                  title={t("compareHint")}
                >
                  <Columns3 aria-hidden="true" />
                  {compared ? t("inComparison") : t("compare")}
                </Button>
              </div>
              <div className="detail-actions">
                <Button onClick={() => openStudio("tailor", job.id)} size="sm" variant="emmy">
                  <FileText aria-hidden="true" />
                  {t("studioTailorShort")}
                </Button>
                <Button onClick={() => openStudio("letter", job.id)} size="sm" variant="emmy">
                  <Mail aria-hidden="true" />
                  {t("studioLetterShort")}
                </Button>
                <Button onClick={() => openStudio("interview", job.id)} size="sm" variant="emmy">
                  <MessagesSquare aria-hidden="true" />
                  {t("studioInterviewShort")}
                </Button>
              </div>
            </header>
            <section className="detail-section" aria-label={t("jobFacts")}>
              <dl className="kv">
                <dt>{t("salary")}</dt>
                <dd>
                  {salary ?? t("salaryNotSpecified")}
                  {job.salaryUsdYear && job.salaryCurrency !== "USD" ? (
                    <span className="faint">
                      {" "}
                      · ≈ {formatUsdYear(job.salaryUsdYear)} {t("perYearUsd")}
                    </span>
                  ) : null}
                </dd>
                <dt>{t("workMode")}</dt>
                <dd>{job.remoteMode ? remoteModeLabels[job.remoteMode] : t("unknown")}</dd>
                <dt>{t("seniority")}</dt>
                <dd>{job.seniority ? seniorityLabels[job.seniority] : t("unknown")}</dd>
                <dt>{t("employment")}</dt>
                <dd>{job.employmentType ? employmentTypeLabels[job.employmentType] : t("unknown")}</dd>
              </dl>
            </section>
            <MatchSection
              breakdown={match.data}
              hasProfile={match.hasProfile}
              isError={match.isError}
              isLoading={match.isPending}
            />
            {job.skills.length > 0 ? (
              <section className="detail-section" aria-label={t("jobSkills")}>
                <h3>{t("jobSkills")}</h3>
                <div className="chips">
                  {job.skills.map((skill) => (
                    <span className="chip" key={skill}>
                      <span>{normalizeSkillLabel(skill)}</span>
                    </span>
                  ))}
                </div>
              </section>
            ) : null}
            <section className="detail-section" aria-label={t("freshnessAndSource")}>
              <h3>{t("freshnessAndSource")}</h3>
              <Lifecycle job={job} />
            </section>
            <section className="detail-section" aria-label={t("description")}>
              <h3>{t("description")}</h3>
              {job.description.trim() ? (
                <JobDescription description={job.description} />
              ) : (
                <p className="faint m-0">{t("noDescription")}</p>
              )}
            </section>
          </>
        )}
      </div>
    </aside>
  );
}

export type { JobSummary };
