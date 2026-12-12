import { useQuery } from "@tanstack/react-query";
import { Trash2, Pencil, Plus } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useAppUiStore } from "@/app/store/appUiStore";
import { SourceCredit } from "@/components/SourceCredit";
import { Dialog } from "@/components/ui/dialog";
import { ResourceState } from "@/components/ui/resource";
import { Button } from "@/components/ui/button";
import { CompanyAvatar } from "@/components/ui/company-avatar";
import { isExpiredListing } from "@/features/feed/freshness";
import { useJobDetail } from "@/features/job/hooks/useJobDetail";
import { jobIdSchema } from "@/lib/catalog";
import { formatDateTime, toLocalInputValue } from "@/lib/format";
import { t, type MessageKey } from "@/lib/i18n";
import { useAction } from "@/lib/useAction";
import {
  workspaceApi as api,
  workspaceKeys,
  STAGES,
  stageSchema,
  interviewKindSchema,
  interviewOutcomeSchema,
  type Interview,
  type ApplicationDetail,
  type Note,
} from "@/lib/workspace";
import { stageLabel } from "./stages";
import { useDeleteApplication, useUpdateApplication } from "./hooks";

interface InterviewDraft {
  day?: Date;
  interviewId?: string;
}

function InterviewForm({ id, item, close, day, advancesStage }: {
  id: string;
  item?: Interview;
  day?: Date;
  advancesStage: boolean;
  close: () => void;
}) {
  const action = useAction("workspace");
  const startField = useRef<HTMLInputElement>(null);
  useEffect(() => { startField.current?.focus(); }, []);
  const [starts] = useState(() => {
    if (item) return toLocalInputValue(new Date(item.startsAt));
    const date = day ? new Date(day) : new Date();
    if (!day) date.setDate(date.getDate() + 1);
    date.setHours(10, 0, 0, 0);
    return toLocalInputValue(date);
  });
  return (
    <form
      className="panel grid gap-3 p-3"
      onSubmit={(event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        action.run(
          () =>
            api.saveInterview({
              applicationId: id,
              id: item?.id,
              startsAt: new Date(String(data.get("start"))).toISOString(),
              kind: interviewKindSchema.parse(data.get("kind")),
              durationMinutes: Number(data.get("minutes")),
              location: String(data.get("location")),
              notes: String(data.get("notes")),
              outcome: interviewOutcomeSchema.parse(data.get("outcome")),
            }),
          close,
        );
      }}
    >
      {advancesStage && !item && <p className="evidence-note">{t("boardBeforeMeeting")}</p>}
      <div className="flex flex-wrap gap-3">
        <label className="field flex-1">
          {t("when")}
          <input
            className="input"
            type="datetime-local"
            name="start"
            required
            defaultValue={starts}
            data-autofocus
            ref={startField}
          />
        </label>
        <label className="field">
          {t("duration")}
          <input
            className="input"
            type="number"
            required
            name="minutes"
            min={5}
            max={600}
            defaultValue={item?.durationMinutes ?? 60}
          />
        </label>
      </div>
      <div className="grid grid-cols-2 gap-3">
        <label className="field">
          {t("kind")}
          <select className="select" name="kind" defaultValue={item?.kind}>
            {interviewKindSchema.options.map((v) => (
              <option key={v} value={v}>
                {t(v)}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          {t("outcome")}
          <select className="select" name="outcome" defaultValue={item?.outcome}>
            {interviewOutcomeSchema.options.map((v) => (
              <option key={v} value={v}>
                {t(v)}
              </option>
            ))}
          </select>
        </label>
      </div>
      <label className="field">
        {t("place")}
        <input className="input" name="location" maxLength={500} defaultValue={item?.location ?? ""} />
      </label>
      <textarea
        className="textarea"
        name="notes"
        maxLength={20000}
        defaultValue={item?.notes ?? ""}
        aria-label={t("notes")}
        placeholder={t("notes")}
      />
      <div className="flex gap-2">
        <Button type="submit" variant="primary" disabled={action.busy}>
          {t("save")}
        </Button>
        <Button onClick={close}>{t("cancel")}</Button>
      </div>
    </form>
  );
}

const editedLabels: Readonly<Record<string, MessageKey>> = {
  archived: "boardEventArchived",
  restored: "boardEventRestored",
  note_updated: "boardEventNoteEdited",
  note_deleted: "boardEventNoteDeleted",
  interview_updated: "boardEventInterviewEdited",
  interview_deleted: "boardEventInterviewDeleted",
  reminder_done: "boardEventReminderDone",
  reminder_reopened: "boardEventReminderReopened",
  reminder_deleted: "boardEventReminderDeleted",
};

function DeleteActivity({ busy, label, remove }: { busy: boolean; label: string; remove: () => void }) {
  const [confirm, setConfirm] = useState(false);
  if (!confirm) return (
    <Button icon size="sm" variant="ghost" disabled={busy} aria-label={label} onClick={() => setConfirm(true)}>
      <Trash2 />
    </Button>
  );
  return (
    <span className="activity-confirm">
      <Button size="sm" variant="ghost" onClick={() => setConfirm(false)}>{t("cancel")}</Button>
      <Button size="sm" variant="danger" disabled={busy} onClick={remove}>{t("boardDeleteItem")}</Button>
    </span>
  );
}

function Activity({ data, draft }: { data: ApplicationDetail; draft?: InterviewDraft }) {
  const { id } = data.application;
  const { busy, run } = useAction("workspace");
  const [note, setNote] = useState<Note | null>(null);
  const [interview, setInterview] = useState<Interview | "new" | null>(() => {
    if (draft?.interviewId) return data.interviews.find((meeting) => meeting.id === draft.interviewId) ?? null;
    return draft ? "new" : null;
  });
  const [remind, setRemind] = useState(false);
  return (
    <>
      <section className="section">
        <div className="section-head">
          <h3 className="section-title">{t("reminders")}</h3>
          <Button size="sm" onClick={() => setRemind(!remind)}>
            <Plus />
            {t("addReminder")}
          </Button>
        </div>
        {remind && (
          <form
            className="application-reminder"
            onSubmit={(e) => {
              e.preventDefault();
              const fields = new FormData(e.currentTarget);
              run(
                () =>
                  api.addReminder({
                    applicationId: id,
                    title: String(fields.get("title")),
                    dueAt: new Date(String(fields.get("due"))).toISOString(),
                  }),
                () => setRemind(false),
              );
            }}
          >
            <input
              name="title"
              required
              maxLength={300}
              className="input min-w-0 flex-1"
              aria-label={t("reminder")}
              placeholder={t("reminder")}
            />
            <input required name="due" aria-label={t("when")} type="datetime-local" className="input" />
            <Button variant="primary" type="submit" disabled={busy}>
              {t("save")}
            </Button>
          </form>
        )}
        {data.reminders.map((r) => (
          <div className="flex flex-wrap items-center gap-2" key={r.id}>
            <label className="check flex-1">
              <input
                type="checkbox"
                disabled={busy}
                checked={!!r.doneAt}
                onChange={() => run(() => api.setReminderDone(r.id, !r.doneAt))}
              />
              <span className={r.doneAt ? "line-through muted" : ""}>{r.title}</span>
            </label>
            <span className="muted">{formatDateTime(r.dueAt)}</span>
            <DeleteActivity busy={busy} label={t("delete") + " " + r.title} remove={() => run(() => api.deleteReminder(r.id))} />
          </div>
        ))}
      </section>
      <section className="section">
        <div className="section-head">
          <h3 className="section-title">{t("interviews")}</h3>
          <Button size="sm" onClick={() => setInterview("new")}>
            <Plus />
            {t("addInterview")}
          </Button>
        </div>
        {interview && (
          <InterviewForm
            key={interview === "new" ? "new" : interview.id}
            id={id}
            item={interview === "new" ? undefined : interview}
            day={draft?.day}
            advancesStage={data.application.stage === "saved" || data.application.stage === "applied"}
            close={() => setInterview(null)}
          />
        )}
        {data.interviews.map((i) => (
          <div key={i.id}>
            <div className="flex flex-wrap gap-2 items-center">
              <button className="link-button" onClick={() => setInterview(i)}>
                {formatDateTime(i.startsAt)} · {t(i.kind)}
              </button>
              <span className="badge">{t(i.outcome)}</span>
              <DeleteActivity
                busy={busy}
                label={t("delete") + " " + t(i.kind)}
                remove={() => run(() => api.deleteInterview(i.id), () => {
                  if (interview !== "new" && interview?.id === i.id) setInterview(null);
                })}
              />
            </div>
            <p className="muted whitespace-pre-wrap">{[i.location, i.notes].filter(Boolean).join(" · ")}</p>
          </div>
        ))}
      </section>
      <section className="section">
        <h3 className="section-title">{t("notes")}</h3>
        <form
          className="grid gap-2"
          key={note?.id ?? "new"}
          onSubmit={(e) => {
            e.preventDefault();
            const form = e.currentTarget;
            const body = String(new FormData(form).get("body")).trim();
            if (body)
              run(
                () => (note ? api.updateNote(note.id, body) : api.addNote(id, body)),
                () => {
                  form.reset();
                  setNote(null);
                },
              );
          }}
        >
          <textarea
            name="body"
            className="textarea"
            maxLength={20000}
            required
            aria-label={t("note")}
            defaultValue={note?.body}
            placeholder={t("noteHint")}
          />
          <div className="flex gap-2">
            <Button type="submit" disabled={busy} size="sm">
              {note ? t("save") : t("addNote")}
            </Button>
            {note && (
              <Button onClick={() => setNote(null)} size="sm">
                {t("cancel")}
              </Button>
            )}
          </div>
        </form>
        {data.notes.map((n) => (
          <article key={n.id} className="panel p-3">
            <p className="whitespace-pre-wrap">{n.body}</p>
            <div className="flex flex-wrap gap-1 items-center mt-2">
              <span className="faint mr-auto">{formatDateTime(n.updatedAt)}</span>
              <Button size="sm" variant="ghost" icon aria-label={t("edit")} onClick={() => setNote(n)}>
                <Pencil />
              </Button>
              <DeleteActivity
                busy={busy}
                label={t("delete") + " " + t("note")}
                remove={() => run(() => api.deleteNote(n.id), () => {
                  if (note?.id === n.id) setNote(null);
                })}
              />
            </div>
          </article>
        ))}
      </section>
      <section className="section">
        <h3 className="section-title">{t("history")}</h3>
        <ol className="timeline">
          {data.events.map((e) => (
            <li key={e.id}>
              <span className="tl-dot" />
              <div>
                {t(e.kind === "edited" && e.body && Object.hasOwn(editedLabels, e.body)
                  ? editedLabels[e.body]!
                  : e.kind as MessageKey) ?? e.kind} {e.fromStage && stageLabel(e.fromStage)}{" "}
                {e.toStage && "→ " + stageLabel(e.toStage)}
                <p className="tl-time">{formatDateTime(e.at)}</p>
              </div>
            </li>
          ))}
        </ol>
      </section>
    </>
  );
}

export function ApplicationDrawer({ applicationId: id, onClose, draft }: {
  applicationId: string;
  onClose: () => void;
  draft?: InterviewDraft;
}) {
  const query = useQuery({ queryKey: workspaceKeys.application(id), queryFn: () => api.applicationDetail(id) });
  const update = useUpdateApplication();
  const remove = useDeleteApplication();
  const [confirm, setConfirm] = useState(false);
  const a = query.data?.application;
  const job = jobIdSchema.safeParse(a?.jobId).data;
  // Only the open drawer needs the current listing. A withdrawn job must
  // never prevent access to the user's application history or notes.
  const listing = useJobDetail(job ?? null);
  const detail = listing.isSuccess ? listing.data : undefined;
  const closed = detail && isExpiredListing(detail);
  const open = useAppUiStore((s) => s.openStudio);
  return (
    <Dialog
      open
      className="drawer application-drawer"
      onClose={onClose}
      title={a?.title ?? t("navBoard")}
      footer={
        a && (
          <>
            <Button
              disabled={update.isPending}
              onClick={() => update.mutate({ id, patch: { archived: !a.archived } }, { onSuccess: onClose })}
            >
              {t(a.archived ? "unarchive" : "archive")}
            </Button>
            {confirm && <Button onClick={() => setConfirm(false)}>{t("cancel")}</Button>}
            <Button
              variant="danger"
              disabled={remove.isPending}
              onClick={() => (confirm ? remove.mutate(id, { onSuccess: onClose }) : setConfirm(true))}
            >
              {t(confirm ? "deleteApplication" : "delete")}
            </Button>
          </>
        )
      }
    >
      <ResourceState queries={[query]} />
      {a && query.data && (
        <>
          <div className="application-summary">
            <CompanyAvatar name={a.company} />
            <div>
              <strong>{a.company}</strong>
              <p>{[a.location, a.salaryText].filter(Boolean).join(" · ")}</p>
              {(a.source || detail) && (
                <p className="flex flex-wrap items-center gap-2">
                  <SourceCredit
                    source={detail?.source ?? a.source}
                    jobId={closed ? null : detail?.id}
                    attribution={detail?.attribution}
                  />
                  {closed && <span className="badge badge-bad">{t("statusClosed")}</span>}
                </p>
              )}
            </div>
            {job && !listing.isError && (
              <Button
                size="sm"
                onClick={() => {
                  const ui = useAppUiStore.getState();
                  ui.setScreen("search");
                  ui.selectJob(job);
                }}
              >
                {t("openInSearch")}
              </Button>
            )}
          </div>
          <label className="field">
            {t("applicationStage")}
            <select
              className="select"
              disabled={update.isPending}
              value={a.stage}
              onChange={(e) => update.mutate({ id, patch: { stage: stageSchema.parse(e.target.value) } })}
            >
              {STAGES.map((v) => (
                <option key={v} value={v}>
                  {stageLabel(v)}
                </option>
              ))}
            </select>
          </label>
          {job && !listing.isError && (
            <div className="application-tools" role="group" aria-label={t("navStudio")}>
              <Button size="sm" variant="emmy" onClick={() => open("tailor", job)}>
                {t("studioTailorShort")}
              </Button>
              <Button size="sm" variant="emmy" onClick={() => open("letter", job)}>
                {t("studioLetterShort")}
              </Button>
              <Button size="sm" variant="emmy" onClick={() => open("interview", job)}>
                {t("studioInterviewShort")}
              </Button>
            </div>
          )}
          {a.sourceUrl && <p className="application-source">{a.sourceUrl}</p>}
          <Activity key={id} data={query.data} draft={draft} />
        </>
      )}
    </Dialog>
  );
}
