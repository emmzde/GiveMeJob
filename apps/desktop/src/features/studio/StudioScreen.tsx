import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Files, Trash2, Wand2 } from "lucide-react";
import { useAppUiStore, type StudioTool } from "@/app/store/appUiStore";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/controls";
import { Dialog } from "@/components/ui/dialog";
import { ResourceState } from "@/components/ui/resource";
import { useApplications } from "@/features/board/hooks";
import { useEmmyConfiguration } from "@/features/emmy/hooks";
import { useJobDetail } from "@/features/job/hooks/useJobDetail";
import { careerApi, careerKeys } from "@/lib/career";
import { jobIdSchema, type JobId } from "@/lib/catalog";
import { llmErrorSchema } from "@/lib/emmy";
import { formatDateTime } from "@/lib/format";
import { t, type MessageKey } from "@/lib/i18n";
import { getProfile, profileQueryKey } from "@/lib/profile";
import {
  studioApi as api,
  studioKeys,
  letterToneSchema,
  coverLetterSchema,
  tailoredResumeSchema,
  resumeReviewSchema,
  storedOutlookSchema,
  interviewSessionContentSchema,
  type LetterTone,
  type InterviewSessionContent,
  type EmmyDocument,
  type DocumentKind,
  type Provenance,
} from "@/lib/studio";
import { useAction } from "@/lib/useAction";

const tools: StudioTool[] = ["tailor", "letter", "interview", "review", "outlook", "documents"];
const kinds: Record<DocumentKind, MessageKey> = {
  resume_review: "review",
  tailored_resume: "tailor",
  cover_letter: "letter",
  interview_session: "interview",
  career_outlook: "outlook",
  learning_plan: "plan",
};

function Failure({ error }: { error: unknown }) {
  const result = llmErrorSchema.safeParse(error);
  const messages = {
    timeout: "emmyErrorTimeout",
    schema: "emmyErrorSchema",
    unavailable: "emmyErrorUnavailable",
    transport: "emmyErrorTransport",
    rate_limit: "emmyErrorRateLimit",
    invalid_request: "emmyErrorInvalidRequest",
    local: "emmyErrorLocal",
    tool_limit: "emmyErrorToolLimit",
  } as const;
  return (
    <p role="alert" className="callout callout-bad">
      {result.success ? t(messages[result.data.code]) : t("actionFailed")}
    </p>
  );
}
function List({ label, values }: { label: string; values: string[] }) {
  return values.length ? (
    <section>
      <h3 className="section-title">{label}</h3>
      <ul className="list-disc pl-5">
        {values.map((v, i) => (
          <li key={i}>{v}</li>
        ))}
      </ul>
    </section>
  ) : null;
}
function Warning({ values }: { values: string[] }) {
  return values.length ? (
    <div className="callout callout-warn">
      <strong>{t("unsupported")}</strong> {values.join(", ")}
    </div>
  ) : null;
}
function Origin({ value }: { value: Provenance }) {
  return (
    <p className="ai-mark">
      <Wand2 />
      Emmy · {value.provider} · {value.model}
    </p>
  );
}

function Practice({ id, session }: { id: string; session: InterviewSessionContent }) {
  const cache = useQueryClient();
  const submit = useMutation({
    mutationFn: api.answerQuestion,
    onSuccess: () => cache.invalidateQueries({ queryKey: studioKeys.document(id) }),
  });
  return (
    <>
      <Origin value={session.provenance} />
      {session.questions.map((q, i) => {
        const previous = session.answers.find((a) => a.questionId === q.id);
        const f = previous?.feedback;
        return (
          <section key={q.id} className="section">
            <h3 className="section-title">
              {i + 1}. {q.question}
            </h3>
            <details className="muted">
              <summary>{t("answerHint")}</summary>
              {q.whatGoodLooksLike}
            </details>
            <form
              className="grid gap-2"
              onSubmit={(e) => {
                e.preventDefault();
                submit.mutate({
                  documentId: id,
                  questionId: q.id,
                  answer: String(new FormData(e.currentTarget).get("answer")).trim(),
                });
              }}
            >
              <textarea
                className="textarea"
                required
                minLength={2}
                maxLength={6000}
                aria-label={t("answer") + " " + (i + 1)}
                placeholder={t("answer")}
                name="answer"
                defaultValue={previous?.answer}
              />
              <Button className="justify-self-start" variant="emmy" type="submit" disabled={submit.isPending}>
                {t("evaluate")}
              </Button>
            </form>
            {submit.variables?.questionId === q.id && submit.isError && <Failure error={submit.error} />}
            {f && (
              <article className="panel p-4 grid gap-3">
                <strong>
                  {f.score} · {f.verdict}
                </strong>
                <List label={t("strengths")} values={f.strengths} />
                <List label={t("improve")} values={f.improvements} />
                <List label={t("outline")} values={f.strongerAnswerOutline} />
                {f.followUp && <p>{f.followUp}</p>}
                <Origin value={f.provenance} />
              </article>
            )}
          </section>
        );
      })}
    </>
  );
}

function DocumentBody({ doc }: { doc: EmmyDocument }) {
  const content = doc.content;
  switch (doc.kind) {
    case "cover_letter": {
      const r = coverLetterSchema.safeParse(content).data;
      if (!r) break;
      return (
        <>
          <Origin value={r.provenance} />
          <Warning values={r.unsupported} />
          <h3>{r.subject}</h3>
          <p className="whitespace-pre-wrap select-text">{r.body}</p>
          <span className="muted">
            {t("words")} · {r.wordCount}
          </span>
        </>
      );
    }
    case "resume_review": {
      const r = resumeReviewSchema.safeParse(content).data;
      if (!r) break;
      return (
        <>
          <Origin value={r.provenance} />
          <strong>
            {t("offlineReview")} · {r.analysis.score}/100
          </strong>
          <p>{r.summary}</p>
          <List label={t("strengths")} values={r.strengths} />
          {r.issues.map((x, i) => (
            <div className="panel p-4" key={i}>
              <strong>
                {x.section} · {x.severity}
              </strong>
              <p>{x.problem}</p>
              <p>{x.suggestion}</p>
            </div>
          ))}
          <List label={t("quickWins")} values={r.quickWins} />
        </>
      );
    }
    case "tailored_resume": {
      const r = tailoredResumeSchema.safeParse(content).data;
      if (!r) break;
      return (
        <>
          <Origin value={r.provenance} />
          <p>{r.summary}</p>
          <Warning values={r.summaryUnsupported} />
          {r.droppedItems > 0 && (
            <p className="callout callout-warn">
              {t("dropped")} · {r.droppedItems}
            </p>
          )}
          {r.bullets.map((x, i) => (
            <div key={i} className="panel grid gap-2 p-4">
              <p className="muted">{x.original}</p>
              <strong>{x.rewritten}</strong>
              <Warning values={x.unsupported} />
              <p>{x.reason}</p>
            </div>
          ))}
          <List label={t("emphasize")} values={r.skillsToEmphasize} />
          <List label={t("missing")} values={r.gapsToAddress} />
        </>
      );
    }
    case "career_outlook": {
      const stored = storedOutlookSchema.safeParse(content).data;
      if (!stored) break;
      const { outlook: r, report } = stored;
      return (
        <>
          <Origin value={r.provenance} />
          <p className="muted">
            {t("sample")} · {report.gap.targetJobs} · {formatDateTime(report.gap.generatedAt)}
          </p>
          <Warning values={r.unverifiedNumbers} />
          <h3>{r.headline}</h3>
          <List label={t("outlook")} values={r.outlook} />
          <List label={t("opportunities")} values={r.opportunities} />
          <List label={t("risks")} values={r.risks} />
          {r.nextSteps.map((x, i) => (
            <div key={i}>
              <strong>
                {x.horizon} · {x.title}
              </strong>
              <p>{x.detail}</p>
            </div>
          ))}
        </>
      );
    }
    case "interview_session": {
      const r = interviewSessionContentSchema.safeParse(content).data;
      if (r) return <Practice id={doc.id} session={r} />;
      break;
    }
    case "learning_plan":
      return <pre className="whitespace-pre-wrap">{JSON.stringify(content, null, 2)}</pre>;
  }
  return <p role="alert">{t("loadFailed")}</p>;
}

function Documents({ id, select }: { id: string | null; select: (id: string | null) => void }) {
  const list = useQuery({ queryKey: studioKeys.documents, queryFn: () => api.listDocuments() });
  const doc = useQuery({ queryKey: studioKeys.document(id ?? ""), queryFn: () => api.getDocument(id!), enabled: !!id });
  const [remove, setRemove] = useState<string | null>(null);
  const action = useAction("studio");
  if (id)
    return (
      <>
        <Button onClick={() => select(null)}>{t("documents")}</Button>
        <ResourceState queries={[doc]} />
        {doc.data && (
          <article className="prose grid gap-4 mt-5">
            <h2 className="subheading">{doc.data.title}</h2>
            <DocumentBody key={id} doc={doc.data} />
          </article>
        )}
      </>
    );
  return (
    <>
      <h2 className="subheading">{t("documents")}</h2>
      <ResourceState queries={[list]} />
      {list.data && !list.data.length && (
        <EmptyState icon={<Files />} title={t("noDocuments")}>
          {t("docHint")}
        </EmptyState>
      )}
      {list.data?.map((d) => (
        <div className="setting-row" key={d.id}>
          <button className="setting-text text-left" onClick={() => select(d.id)}>
            <strong>{d.title}</strong>
            <p className="muted">
              {t(kinds[d.kind])} · {formatDateTime(d.updatedAt)}
            </p>
          </button>
          <Button icon variant="ghost" aria-label={t("delete") + " " + d.title} onClick={() => setRemove(d.id)}>
            <Trash2 />
          </Button>
        </div>
      ))}
      <Dialog
        title={t("deleteDocument")}
        open={!!remove}
        onClose={() => setRemove(null)}
        footer={
          <Button
            variant="danger"
            disabled={action.busy}
            onClick={() =>
              remove &&
              action.run(
                () => api.deleteDocument(remove),
                () => setRemove(null),
              )
            }
          >
            {t("delete")}
          </Button>
        }
      >
        {list.data?.find((d) => d.id === remove)?.title}
      </Dialog>
    </>
  );
}

function Generator({
  tool,
  jobId,
  show,
}: {
  tool: Exclude<StudioTool, "documents">;
  jobId: JobId | null;
  show: (id: string) => void;
}) {
  const { language, setScreen, openSettings, openStudio } = useAppUiStore();
  const config = useEmmyConfiguration();
  const resume = useQuery({ queryKey: careerKeys.resume, queryFn: careerApi.getResume });
  const profile = useQuery({ queryKey: profileQueryKey, queryFn: getProfile });
  const apps = useApplications();
  const job = useJobDetail(jobId);
  const cache = useQueryClient();
  const [tone, setTone] = useState<LetterTone>("professional");
  const [note, setNote] = useState("");
  const needsJob = tool !== "review" && tool !== "outlook";
  const start = useMutation({
    mutationFn: async () => {
      if (tool === "review") return api.reviewResume(language);
      if (tool === "outlook") return api.careerOutlook(language);
      if (!jobId) throw new Error();
      if (tool === "interview") return api.startInterview(jobId, language);
      if (tool === "letter") return api.coverLetter({ jobId, language, note, tone });
      return api.tailorResume(jobId, language);
    },
    onSuccess: async () => {
      await cache.invalidateQueries({ queryKey: studioKeys.documents });
    },
  });
  const options = new Map<string, string>();
  if (job.data && jobId) options.set(jobId, job.data.title + " · " + job.data.company);
  for (const a of apps.data ?? []) if (a.jobId && !a.archived) options.set(a.jobId, a.title + " · " + a.company);
  const ready =
    !!config.data?.available && (tool === "outlook" ? !!profile.data : !!resume.data) && (!needsJob || !!job.data);
  return (
    <div className="grid gap-4">
      <h2 className="subheading">{t(tool)}</h2>
      <ResourceState
        queries={[config, tool === "outlook" ? profile : resume, ...(needsJob ? [apps, ...(jobId ? [job] : [])] : [])]}
      />
      {needsJob && (
        <div className="flex items-end gap-2">
          <label className="field flex-1 min-w-0">
            {t("jobTitle")}
            <select
              className="select w-full"
              value={jobId ?? ""}
              onChange={(e) => openStudio(tool, jobIdSchema.parse(e.target.value))}
            >
              <option value="" disabled>
                {t("detailEmptyTitle")}
              </option>
              {Array.from(options).map(([id, title]) => (
                <option key={id} value={id}>
                  {title}
                </option>
              ))}
            </select>
          </label>
          <Button onClick={() => setScreen("search")}>{t("navSearch")}</Button>
        </div>
      )}
      {tool === "outlook" ? (
        profile.data === null && <Button onClick={() => setScreen("profile")}>{t("matchFillProfile")}</Button>
      ) : (
        <div className="setting-row">
          <span className="setting-text">{resume.data?.fileName ?? t("resume")}</span>
          <Button onClick={() => setScreen("profile")}>{resume.data ? t("navProfile") : t("importResume")}</Button>
        </div>
      )}
      {tool === "letter" && (
        <>
          <label className="field">
            {t("tone")}
            <select className="select" value={tone} onChange={(e) => setTone(letterToneSchema.parse(e.target.value))}>
              {letterToneSchema.options.map((v) => (
                <option value={v} key={v}>
                  {t(v)}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            {t("note")}
            <textarea className="textarea" value={note} maxLength={1000} onChange={(e) => setNote(e.target.value)} />
          </label>
        </>
      )}
      <div className="callout callout-emmy">
        <Wand2 />
        {t(tool === "outlook" ? "outlookInput" : "resumeInput")}
      </div>
      {config.data && !config.data.available ? (
        <Button className="justify-self-start" onClick={() => openSettings("emmy")}>
          {t("emmyConfigureProviders")}
        </Button>
      ) : (
        <Button
          className="justify-self-start"
          variant="emmy"
          disabled={!ready || start.isPending}
          onClick={() => start.mutate(undefined, { onSuccess: (value) => show(value.document.id) })}
        >
          <Wand2 />
          {t(start.isPending ? "emmyWorking" : "runStudio")}
        </Button>
      )}
      {start.isError && <Failure error={start.error} />}
    </div>
  );
}

export function StudioScreen() {
  const { studio, selectedId, openStudio } = useAppUiStore();
  const [id, select] = useState<string | null>(null);
  const jobId = studio.jobId ?? selectedId;
  return (
    <section className="screen">
      <header className="screen-header">
        <Wand2 size={18} className="text-[var(--emmy)]" />
        <h1 className="screen-title">{t("navStudio")}</h1>
      </header>
      <div className="studio-grid">
        <nav className="studio-nav" aria-label={t("navStudio")}>
          {tools.map((key) => (
            <button
              className="nav-item"
              key={key}
              aria-current={key === studio.tool ? "page" : undefined}
              onClick={() => {
                select(null);
                openStudio(key, jobId);
              }}
            >
              {t(key)}
            </button>
          ))}
        </nav>
        <div className="studio-main screen-pad" key={studio.tool}>
          <div className="max-w-[760px] mx-auto">
            {studio.tool === "documents" ? (
              <Documents id={id} select={select} />
            ) : (
              <Generator
                tool={studio.tool}
                jobId={jobId}
                show={(newId) => {
                  select(newId);
                  openStudio("documents", jobId);
                }}
              />
            )}
          </div>
        </div>
      </div>
    </section>
  );
}
