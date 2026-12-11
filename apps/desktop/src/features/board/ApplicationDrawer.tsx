import { useQuery } from "@tanstack/react-query";
import { Trash2, Pencil, Plus } from "lucide-react";
import { useState } from "react";
import { useAppUiStore } from "@/app/store/appUiStore";
import { Dialog } from "@/components/ui/dialog";
import { ResourceState } from "@/components/ui/resource";
import { Button } from "@/components/ui/button";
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

function InterviewForm({ id, item, close }: { id: string; item?: Interview; close: () => void }) {
  const action = useAction("workspace");
  const [starts] = useState(() => toLocalInputValue(item ? new Date(item.startsAt) : new Date(Date.now() + 86400000)));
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
      <div className="flex gap-3">
        <label className="field flex-1">
          {t("when")}
          <input className="input" type="datetime-local" name="start" required defaultValue={starts} />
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

function Activity({ data }: { data: ApplicationDetail }) {
  const { id } = data.application;
  const { busy, run } = useAction("workspace");
  const [note, setNote] = useState<Note | null>(null);
  const [interview, setInterview] = useState<Interview | "new" | null>(null);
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
            className="flex gap-2"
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
          <div className="flex items-center gap-2" key={r.id}>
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
            <Button
              icon
              size="sm"
              variant="ghost"
              aria-label={t("delete") + " " + r.title}
              onClick={() => run(() => api.deleteReminder(r.id))}
            >
              <Trash2 />
            </Button>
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
            close={() => setInterview(null)}
          />
        )}
        {data.interviews.map((i) => (
          <div key={i.id}>
            <div className="flex gap-2 items-center">
              <button className="link-button" onClick={() => setInterview(i)}>
                {formatDateTime(i.startsAt)} · {t(i.kind)}
              </button>
              <span className="badge">{t(i.outcome)}</span>
              <Button
                className="ml-auto"
                size="sm"
                variant="ghost"
                icon
                aria-label={t("delete") + " " + t(i.kind)}
                onClick={() =>
                  run(
                    () => api.deleteInterview(i.id),
                    () => setInterview(null),
                  )
                }
              >
                <Trash2 />
              </Button>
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
            <div className="flex gap-1 items-center mt-2">
              <span className="faint mr-auto">{formatDateTime(n.updatedAt)}</span>
              <Button size="sm" variant="ghost" icon aria-label={t("edit")} onClick={() => setNote(n)}>
                <Pencil />
              </Button>
              <Button
                size="sm"
                variant="ghost"
                icon
                aria-label={t("delete")}
                onClick={() =>
                  run(
                    () => api.deleteNote(n.id),
                    () => setNote(null),
                  )
                }
              >
                <Trash2 />
              </Button>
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
                {t(e.kind as MessageKey) ?? e.kind} {e.fromStage && stageLabel(e.fromStage)}{" "}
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

export function ApplicationDrawer({ applicationId: id, onClose }: { applicationId: string; onClose: () => void }) {
  const query = useQuery({ queryKey: workspaceKeys.application(id), queryFn: () => api.applicationDetail(id) });
  const update = useUpdateApplication();
  const remove = useDeleteApplication();
  const [confirm, setConfirm] = useState(false);
  const a = query.data?.application;
  const job = jobIdSchema.safeParse(a?.jobId).data;
  const open = useAppUiStore((s) => s.openStudio);
  return (
    <Dialog
      open
      className="drawer"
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
          <p className="muted mb-3">{[a.company, a.location, a.salaryText].filter(Boolean).join(" · ")}</p>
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
          {job && (
            <div className="flex gap-2 flex-wrap mt-3">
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
          {a.sourceUrl && <p className="muted select-text mt-3">{a.sourceUrl}</p>}
          <Activity key={id} data={query.data} />
        </>
      )}
    </Dialog>
  );
}
