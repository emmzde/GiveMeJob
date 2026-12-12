import { useMutation } from "@tanstack/react-query";
import {
  AlertCircle,
  Briefcase,
  ChevronDown,
  ChevronUp,
  CircleDollarSign,
  CircleGauge,
  Clock3,
  Columns3,
  ExternalLink,
  FileText,
  Layers,
  Laptop,
  Mail,
  MessagesSquare,
  Sparkles,
  X,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { MAX_COMPARE } from "@/app/store/appUiStore";
import { toast } from "@/app/store/toastStore";
import { Button } from "@/components/ui/button";
import { CompanyAvatar } from "@/components/ui/company-avatar";
import { Menu } from "@/components/ui/popover";
import { EmptyState } from "@/components/ui/controls";
import { TrackButton } from "@/features/board/TrackButton";
import { freshnessDot, isExpiredListing } from "@/features/feed/freshness";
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
import { jobText } from "@/features/sync/presentation";
import { openApplication, openOriginalJob } from "@/lib/catalog";
import { SourceCredit } from "@/components/SourceCredit";
import type { JobDetail as JobDetailData, JobId, JobSummary } from "@/lib/catalog";
import { formatDate, formatDateTime, formatNumber, formatRelative, formatUsdYear } from "@/lib/format";
import { t } from "@/lib/i18n";
import { isEditableTarget, shortcutKey } from "@/lib/keyboard";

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
          <dt>{lifecycle.origin === "seed" ? jobText("archive") : t("firstSeen")}</dt>
          <dd>{formatDate(lifecycle.firstSeenAt)}</dd>
          <dt>{t("lastConfirmed")}</dt>
          <dd title={formatDateTime(lifecycle.lastSeenAt) ?? undefined}>
            {lifecycle.lastSeenAt
              ? formatDateTime(lifecycle.lastSeenAt)
              : jobText("notConfirmed")}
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
      <dd><SourceCredit source={job.source} attribution={job.attribution} /></dd>
      <dt>{t("sourceSynced")}</dt>
      <dd>{formatDateTime(lifecycle?.sourceSyncedAt) ?? t("syncNever")}</dd>
      {lifecycle && lifecycle.alsoPostedOn.length > 0 ? (
        <>
          <dt>{t("alsoPostedOn")}</dt>
          <dd>{lifecycle.alsoPostedOn.map((link) => formatSourceLabel(link.source)).join(", ")}</dd>
        </>
      ) : null}
    </dl>
  );
}

interface JobDetailProps {
  jobId: JobId | null;
  position?: { index: number; total: number };
  onClose(): void;
  onPrevious?(): void;
  onNext?(): void;
  active: boolean;
}

function StudioActions({ jobId }: { jobId: JobId }) {
  const [open, setOpen] = useState(false);
  const anchor = useRef<HTMLButtonElement>(null);
  const openStudio = useAppUiStore((s) => s.openStudio);
  return (
    <>
      <Button
        ref={anchor}
        variant="emmy"
        title={t("navStudio")}
        aria-label={t("navStudio")}
        aria-expanded={open}
        aria-haspopup="menu"
        onClick={() => setOpen(!open)}
      >
        <Sparkles aria-hidden /> Emmy <ChevronDown aria-hidden />
      </Button>
      <Menu
        open={open}
        onClose={() => setOpen(false)}
        anchorRef={anchor}
        label={t("navStudio")}
        align="end"
        items={[
          {
            id: "tailor",
            icon: <FileText />,
            label: t("studioTailorShort"),
            onSelect: () => openStudio("tailor", jobId),
          },
          { id: "letter", icon: <Mail />, label: t("studioLetterShort"), onSelect: () => openStudio("letter", jobId) },
          {
            id: "interview",
            icon: <MessagesSquare />,
            label: t("studioInterviewShort"),
            onSelect: () => openStudio("interview", jobId),
          },
        ]}
      />
    </>
  );
}

// The outgoing inspector stays painted but non-interactive while the list
// regains its full width, selection and keyboard focus immediately.
export function JobDetail({
  open = true,
  updating = false,
  ...props
}: JobDetailProps & { open?: boolean; updating?: boolean }) {
  const { jobId, position } = props;
  const [last, setLast] = useState<{
    id: JobId;
    index?: number;
    backwards: boolean;
  } | null>(null);
  if (open && jobId && jobId !== last?.id) {
    setLast({
      id: jobId,
      index: position?.index,
      backwards: position !== undefined && last?.index !== undefined && position.index < last.index,
    });
  }
  useEffect(() => {
    // Filtering temporarily clears the selection. Don't widen and re-shrink the
    // list while the next result set replaces the previous one.
    if (open || updating || !last) return;
    const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    const timer = window.setTimeout(() => setLast(null), reduced ? 0 : 190);
    return () => window.clearTimeout(timer);
  }, [last, open, updating]);

  if (!open && !last) return null;
  return (
    <Inspector
      {...props}
      active={open && props.active}
      jobId={open ? jobId : last?.id ?? null}
      leaving={!open && !updating}
      updating={updating}
      backwards={last?.backwards ?? false}
    />
  );
}

function Inspector({
  jobId, position, onClose, onPrevious, onNext, active, leaving, backwards, updating,
}: JobDetailProps & { leaving: boolean; backwards: boolean; updating: boolean }) {
  const inspector = useRef<HTMLElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const indexButton = useRef<HTMLButtonElement>(null);
  const [indexOpen, setIndexOpen] = useState(false);
  const detail = useJobDetail(jobId);
  const match = useJobMatch(jobId);
  const compareIds = useAppUiStore((state) => state.compareIds);
  const toggleCompare = useAppUiStore((state) => state.toggleCompare);
  const openOriginal = useMutation({
    mutationFn: (id: JobId) => openOriginalJob(id),
    onError: () => toast(t("openOriginalError"), { tone: "bad" }),
  });
  const application = useMutation({
    mutationFn: (id: JobId) => openApplication(id),
    onError: () => toast(t("openOriginalError"), { tone: "bad" }),
  });
  const compared = jobId !== null && compareIds.includes(jobId);

  // A narrow inspector takes the place of the list. Keep keyboard focus in view.
  useEffect(() => {
    const panel = inspector.current;
    const layout = panel?.parentElement;
    if (!active || !panel || !layout) return;
    let compact = false;
    function syncFocus() {
      if (!panel || !layout) return;
      const wasCompact = compact;
      compact = getComputedStyle(panel).position === "absolute";
      if (!compact || wasCompact) return;
      const focused = document.activeElement;
      if (focused === document.body || layout.querySelector(".jobs-main")?.contains(focused) ||
        focused?.closest(".job-filter-popover")) {
        closeButton.current?.focus({ preventScroll: true });
      }
    }
    syncFocus();
    const observer = new ResizeObserver(syncFocus);
    observer.observe(layout);
    return () => observer.disconnect();
  }, [active]);

  function jump(section: string) {
    const target = inspector.current?.querySelector<HTMLElement>(`[data-jump="${section}"]`);
    target?.focus({ preventScroll: true });
    target?.scrollIntoView?.({ block: "start" });
  }

  useEffect(() => {
    if (!active || jobId === null) return;
    const id = jobId;
    function onKey(event: KeyboardEvent): void {
      if (
        useAppUiStore.getState().emmyExpanded ||
        (event.target instanceof Element && event.target.closest(".emmy-panel"))
      )
        return;
      if (event.defaultPrevented || event.ctrlKey || event.altKey || event.metaKey || isEditableTarget(event.target))
        return;
      if (document.querySelector('[role="dialog"], [role="menu"]')) return;
      const key = shortcutKey(event);
      const fromInspector = event.target instanceof Element && inspector.current?.contains(event.target);
      if ((key === "j" || key === "k") && (fromInspector || useAppUiStore.getState().screen === "foryou")) {
        event.preventDefault();
        if (key === "j") onNext?.();
        else onPrevious?.();
      } else if (key === "o") {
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
  }, [active, jobId, onClose, onPrevious, onNext, openOriginal, toggleCompare]);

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
  const rated = match.data?.skills;
  const reviewedSkills = new Set(
    rated ? [...rated.matched, ...rated.missing, ...rated.matchedSoft, ...rated.missingSoft] : [],
  );
  const additionalSkills = job?.skills.filter((skill) => !reviewedSkills.has(skill)) ?? [];

  return (
    <aside
      aria-label={t("jobDetails")}
      className="jobs-detail"
      ref={inspector}
      data-leaving={leaving}
      aria-busy={updating || undefined}
      aria-hidden={leaving || undefined}
      inert={leaving || updating}
    >
      <div className="inspector-bar">
        <Button
          className="inspector-index"
          ref={indexButton}
          variant="ghost"
          disabled={!job}
          aria-haspopup="menu"
          aria-expanded={indexOpen}
          onClick={() => setIndexOpen(!indexOpen)}
        >
          {t("jobDetails")} <ChevronDown aria-hidden />
        </Button>
        <Menu
          open={indexOpen}
          onClose={() => setIndexOpen(false)}
          anchorRef={indexButton}
          label={t("jobDetails")}
          items={[
            { id: "overview", icon: <Briefcase />, label: t("jobFacts"), onSelect: () => jump("overview") },
            { id: "match", icon: <CircleGauge />, label: t("matchTitle"), onSelect: () => jump("match") },
            { id: "description", icon: <FileText />, label: t("description"), onSelect: () => jump("description") },
            { id: "source", icon: <Clock3 />, label: t("freshnessAndSource"), onSelect: () => jump("source") },
          ]}
        />
        {position && (
          <span className="inspector-position tabular" key={jobId}>
            {formatNumber(position.index + 1)} / {formatNumber(position.total)}
          </span>
        )}
        {(onPrevious || onNext) && (
          <>
            <Button
              icon
              variant="ghost"
              aria-label={t("previousJob")}
              aria-keyshortcuts="K"
              title={t("previousJob") + " (K)"}
              disabled={!onPrevious}
              onClick={onPrevious}
            >
              <ChevronUp aria-hidden />
            </Button>
            <Button
              icon
              variant="ghost"
              aria-label={t("nextJob")}
              aria-keyshortcuts="J"
              title={t("nextJob") + " (J)"}
              disabled={!onNext}
              onClick={onNext}
            >
              <ChevronDown aria-hidden />
            </Button>
            <span className="action-divider" />
          </>
        )}
        <Button
          aria-keyshortcuts="C"
          icon
          variant="ghost"
          aria-label={compared ? t("inComparison") : t("compare")}
          aria-pressed={compared}
          data-pressed={compared}
          disabled={!job || (!compared && compareIds.length >= MAX_COMPARE)}
          onClick={() => toggleCompare(jobId)}
          title={t("compareHint") + " (C)"}
        >
          <Columns3 aria-hidden="true" />
        </Button>

        <Button
          aria-label={t("closeDetails")}
          ref={closeButton}
          aria-keyshortcuts="Escape"
          title={t("closeDetails") + " (Esc)"}
          icon
          onClick={onClose}
          variant="ghost"
        >
          <X aria-hidden />
        </Button>
      </div>
      <div className="detail-scroll" key={jobId} data-backwards={backwards}>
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
            <header className="detail-head" data-jump="overview" tabIndex={-1}>
              <div className="detail-titleline">
                <CompanyAvatar name={job.company} size="lg" />
                <div className="grid min-w-0 flex-1 gap-1">
                  <h2 className="detail-title">{normalizeJobTitle(job.title)}</h2>
                  <span className="detail-company">
                    {job.company}
                    {job.locationText ? <span className="faint"> · {job.locationText}</span> : null}
                  </span>
                </div>
              </div>
              <div className="job-provenance">
                <button
                  type="button"
                  className="link-button"
                  title={job.sourceUrl}
                  disabled={openOriginal.isPending}
                  onClick={() => openOriginal.mutate(job.id)}
                >
                  {formatSourceLabel(job.source)}
                  <ExternalLink aria-hidden="true" />
                </button>
                <span>{t("posted")}: {formatDate(job.postedAt) ?? jobText("noDate")}</span>
                {job.lifecycle?.sourceSyncedAt && (
                  <span title={formatDateTime(job.lifecycle.sourceSyncedAt) ?? undefined}>
                    {t("sourceSynced")}: {formatRelative(job.lifecycle.sourceSyncedAt)}
                  </span>
                )}
              </div>
              {isExpiredListing(job) ? (
                <div className="callout callout-bad">
                  <AlertCircle aria-hidden />
                  <span>{t("jobClosedNotice")}</span>
                </div>
              ) : job.lifecycle?.status === "stale" ? (
                <div className="callout callout-warn">
                  <AlertCircle aria-hidden />
                  <span>
                    {job.lifecycle.origin === "seed" && !job.lifecycle.lastSeenAt
                      ? `${jobText("archive")} · ${formatDate(job.lifecycle.firstSeenAt)}. ${jobText("archivedListing")}`
                      : t("jobStaleNotice")}
                  </span>
                </div>
              ) : null}
              <div className="detail-actions">
                <TrackButton jobId={job.id} />
                {job.source === "himalayas" && job.lifecycle?.status === "active" && !isExpiredListing(job) &&
                  job.snapshotVersion === "sync" && job.applyUrl?.startsWith("https://") ? (
                  <Button
                    className="detail-original"
                    aria-label={t("applyAtSource")}
                    title={t("applyAtSource")}
                    disabled={application.isPending}
                    onClick={() => application.mutate(job.id)}
                  >
                    <ExternalLink aria-hidden="true" />
                    <span>{t("applyAtSource")}</span>
                  </Button>
                ) : (
                <Button
                  className="detail-original"
                  aria-keyshortcuts="O"
                  aria-label={openOriginal.isPending ? t("openingOriginal") : t("openOriginal")}
                  title={t("openOriginal") + " (O)"}
                  disabled={openOriginal.isPending}
                  onClick={() => openOriginal.mutate(job.id)}
                >
                  <ExternalLink aria-hidden="true" />
                  <span>{openOriginal.isPending ? t("openingOriginal") : t("openOriginal")}</span>
                </Button>
                )}
                <StudioActions jobId={job.id} />
              </div>
            </header>
            <section className="detail-section facts" aria-label={t("jobFacts")}>
              <dl className="kv">
                <dt>
                  <CircleDollarSign aria-hidden />
                  {t("salary")}
                </dt>
                <dd className="detail-salary" data-empty={salary === null}>
                  {salary ?? t("salaryNotSpecified")}
                  {job.salaryUsdYear && job.salaryCurrency !== "USD" ? (
                    <span className="faint" title={jobText("referenceFx")}>
                      {" "}
                      · ≈ {formatUsdYear(job.salaryUsdYear)} {t("perYearUsd")}
                    </span>
                  ) : null}
                </dd>
                <dt>
                  <Laptop aria-hidden />
                  {t("workMode")}
                </dt>
                <dd>{job.remoteMode ? remoteModeLabels[job.remoteMode] : t("unknown")}</dd>
                <dt>
                  <Layers aria-hidden />
                  {t("seniority")}
                </dt>
                <dd>{job.seniority ? seniorityLabels[job.seniority] : t("unknown")}</dd>
                <dt>
                  <Briefcase aria-hidden />
                  {t("employment")}
                </dt>
                <dd>{job.employmentType ? employmentTypeLabels[job.employmentType] : t("unknown")}</dd>
              </dl>
            </section>
            <MatchSection
              lifecycleStatus={job.lifecycle?.status}
              breakdown={match.data}
              hasProfile={match.hasProfile}
              isError={match.isError}
              isLoading={match.isPending}
            />
            {additionalSkills.length > 0 ? (
              <section className="detail-section" aria-label={t("jobSkills")}>
                <h3>{t("jobSkills")}</h3>
                <div className="chips">
                  {additionalSkills.map((skill) => (
                    <span className="chip" key={skill}>
                      <span>{normalizeSkillLabel(skill)}</span>
                    </span>
                  ))}
                </div>
              </section>
            ) : null}
            <section className="detail-section" aria-label={t("description")} data-jump="description" tabIndex={-1}>
              <h3>{t("description")}</h3>
              {job.description.trim() ? (
                <JobDescription description={job.description} />
              ) : (
                <p className="faint m-0">{t("noDescription")}</p>
              )}
            </section>
            <section className="detail-section" aria-label={t("freshnessAndSource")} data-jump="source" tabIndex={-1}>
              <h3>{t("freshnessAndSource")}</h3>
              <Lifecycle job={job} />
            </section>
          </>
        )}
      </div>
    </aside>
  );
}

export type { JobSummary };
