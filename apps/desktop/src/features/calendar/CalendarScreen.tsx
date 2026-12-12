import { useQuery } from "@tanstack/react-query";
import { CalendarDays, Check, ChevronLeft, ChevronRight, Download, CalendarPlus, X } from "lucide-react";
import { useRef, useState } from "react";
import { useAppUiStore } from "@/app/store/appUiStore";
import { toast } from "@/app/store/toastStore";
import { SourceCredit } from "@/components/SourceCredit";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { ResourceState } from "@/components/ui/resource";
import { ApplicationDrawer } from "@/features/board/ApplicationDrawer";
import { useApplications } from "@/features/board/hooks";
import { formatMonth, formatTime, formatWeekdayDate, sameDay } from "@/lib/format";
import { getLocaleTag, t } from "@/lib/i18n";
import { providerSite } from "@/lib/support";
import { workspaceApi as api, workspaceKeys } from "@/lib/workspace";
import { useAction } from "@/lib/useAction";

export function CalendarScreen() {
  const [month, setMonth] = useState(() => new Date());
  const [step, setStep] = useState<"next" | "previous">();
  const [selectedDay, setSelectedDay] = useState<Date | null>(null);
  const agendaPanel = useRef<HTMLElement>(null);
  const [choose, setChoose] = useState(false);
  const [confirmExport, setConfirmExport] = useState(false);
  const [draft, setDraft] = useState<{ day?: Date; interviewId?: string }>();
  const completion = useAction("workspace");
  const { applicationId, openApplication, setScreen } = useAppUiStore();
  const apps = useApplications();
  const sources = new Map(apps.data?.map((app) => [app.id, app.jobId ? providerSite(app.source) : null]));
  const meetings = useQuery({ queryKey: workspaceKeys.interviews, queryFn: () => api.listInterviews() });
  const reminders = useQuery({ queryKey: workspaceKeys.reminders, queryFn: () => api.listReminders() });
  const action = useAction();
  const year = month.getFullYear(),
    m = month.getMonth();
  const first = new Date(year, m, 1);
  const offset = (first.getDay() + 6) % 7;
  const events = [
    ...(meetings.data ?? []).map((x) => ({
      id: x.id,
      app: x.applicationId,
      at: new Date(x.startsAt),
      label: x.applicationLabel,
      detail: [t(x.kind), x.location, t(x.outcome)].filter(Boolean).join(" · "),
      kind: "interview",
    })),
    ...(reminders.data ?? []).map((x) => ({
      id: x.id,
      app: x.applicationId,
      at: new Date(x.dueAt),
      label: x.title,
      detail: x.applicationLabel ?? t("reminder"),
      kind: "reminder",
    })),
  ].sort((a, b) => a.at.getTime() - b.at.getTime());
  const days = Array.from({ length: 42 }, (_, i) => new Date(year, m, 1 - offset + i)).map((date) => ({
    date,
    items: events.filter((x) => sameDay(x.at, date)),
  }));
  const monthEvents = days.filter((day) => day.date.getMonth() === m && day.items.length);
  const selected = selectedDay && monthEvents.find((day) => sameDay(day.date, selectedDay));
  const agenda = selected ? [selected] : monthEvents;
  const week = new Intl.DateTimeFormat(getLocaleTag(), { weekday: "short" });
  const today = new Date();

  function showMonth(date: Date) {
    if (date.getMonth() !== m || date.getFullYear() !== year) setStep(date < month ? "previous" : "next");
    setMonth(date);
    setSelectedDay(null);
  }

  function toggleDay(date: Date) {
    if (date.getMonth() !== m) setStep(date < month ? "previous" : "next");
    setMonth(date);
    const clear = selected && sameDay(selected.date, date);
    setSelectedDay(clear ? null : date);
    if (!clear) {
      requestAnimationFrame(() => {
        const panel = agendaPanel.current;
        if (panel && panel.getBoundingClientRect().top >= window.innerHeight - 96) {
          panel.scrollIntoView({ block: "nearest" });
        }
      });
    }
  }

  function schedule(day?: Date) {
    setDraft({ day });
    setChoose(true);
  }

  function openEvent(event: (typeof events)[number]) {
    if (!event.app) {
      toggleDay(event.at);
      return;
    }
    setDraft(event.kind === "interview" ? { interviewId: event.id } : undefined);
    openApplication(event.app);
  }

  return (
    <section className="screen calendar-screen">
      <header className="screen-header">
        <CalendarDays size={18} aria-hidden />
        <h1 className="screen-title">{t("navCalendar")}</h1>
        <div className="screen-actions">
          <Button
            disabled={!meetings.data?.length || action.busy}
            onClick={() => setConfirmExport(true)}
          >
            <Download />
            {t("exportIcs")}
          </Button>
          <Button variant="primary" onClick={() => schedule(selected?.date)}>
            <CalendarPlus />
            {t("addInterview")}
          </Button>
        </div>
      </header>
      <div className="screen-body screen-pad">
        <div className="calendar-layout">
          <div className="calendar-month">
            <div className="flex items-center gap-2 mb-5">
              <h2 className="subheading mr-auto">{formatMonth(month)}</h2>
              <Button size="sm" onClick={() => showMonth(today)}>
                {t("today")}
              </Button>
              <Button icon size="sm" aria-label={t("prevMonth")} onClick={() => showMonth(new Date(year, m - 1, 1))}>
                <ChevronLeft />
              </Button>
              <Button icon size="sm" aria-label={t("nextMonth")} onClick={() => showMonth(new Date(year, m + 1, 1))}>
                <ChevronRight />
              </Button>
            </div>
            <ResourceState queries={[meetings, reminders]} />
            <div key={year + "-" + m} className="calendar-grid panel" data-step={step}>
              {days.slice(0, 7).map(({ date }) => (
                <div className="weekday" key={date.getDay()}>
                  {week.format(date)}
                </div>
              ))}
              {days.map(({ date, items }, index) => (
                <div
                  className="calendar-cell"
                  key={date.getTime()}
                  data-outside={m !== date.getMonth()}
                  data-today={sameDay(today, date)}
                  data-selected={selected ? sameDay(selected.date, date) : false}
                >
                  <button
                    type="button"
                    className="day-filter"
                    data-empty={!items.length}
                    tabIndex={items.length || sameDay(date, first) || sameDay(today, date) ? 0 : -1}
                    onKeyDown={(event) => {
                      const offset: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7 };
                      const move = offset[event.key];
                      if (!move) return;
                      event.preventDefault();
                      const grid = event.currentTarget.closest(".calendar-grid");
                      grid?.querySelectorAll<HTMLButtonElement>(".day-filter")[index + move]?.focus();
                    }}
                    onClick={() => items.length ? toggleDay(date) : schedule(date)}
                    aria-pressed={items.length ? !!selected && sameDay(selected.date, date) : undefined}
                    aria-controls={items.length ? "calendar-agenda" : undefined}
                    aria-label={formatWeekdayDate(date) + ": " + (items.length || t("addInterview"))}
                  >
                    <span className="day">{date.getDate()}</span>
                    {items.length > 2 && <span className="day-count">+{items.length - 2}</span>}
                  </button>
                  {items.slice(0, 2).map((x) => (
                    <button
                      key={x.kind + x.id}
                      className="calendar-event"
                      title={x.label + " · " + x.detail}
                      data-kind={x.kind}
                      onClick={() => openEvent(x)}
                    >
                      {formatTime(x.at)} {x.label}
                    </button>
                  ))}
                </div>
              ))}
            </div>
          </div>
          <aside className="calendar-agenda" id="calendar-agenda" ref={agendaPanel}>
            <div className="agenda-heading">
              <h2 className="subheading" aria-live="polite">{selected ? formatWeekdayDate(selected.date) : t("agenda")}</h2>
              {selected ? (
                <Button size="sm" icon variant="ghost" aria-label={t("agenda")} onClick={() => setSelectedDay(null)}>
                  <X />
                </Button>
              ) : (
                <span>{monthEvents.reduce((sum, day) => sum + day.items.length, 0)}</span>
              )}
            </div>
            {!agenda.length && meetings.data && reminders.data && <p className="muted">{t("noEvents")}</p>}
            <div className="agenda" key={selected?.date.getTime() ?? "month"} data-handoff={!!selected}>
              {agenda.map(({ date, items }) => (
                <div key={date.getTime()}>
                  {!selected && <h3 className="agenda-day">{formatWeekdayDate(date)}</h3>}
                  {items.map((x) => (
                    <div className="agenda-action" key={x.kind + x.id}>
                      <div className="min-w-0 flex-1">
                        <button
                          type="button"
                          data-kind={x.kind}
                          className="agenda-item text-left w-full"
                          onClick={() => openEvent(x)}
                        >
                          <span className="agenda-time">{formatTime(x.at)}</span>
                          {x.label}
                          <span className="muted">{x.detail}</span>
                        </button>
                        {x.app && <SourceCredit className="ml-2 text-[var(--type-meta)]" source={sources.get(x.app)} />}
                      </div>
                      {x.kind === "reminder" && (
                        <Button
                          icon variant="ghost" size="sm"
                          title={t("boardDone")}
                          aria-label={t("boardDone") + " · " + x.label}
                          disabled={completion.busy}
                          onClick={() => completion.run(() => api.setReminderDone(x.id, true))}
                        >
                          <Check />
                        </Button>
                      )}
                    </div>
                  ))}
                </div>
              ))}
            </div>
          </aside>
        </div>
      </div>
      <Dialog title={t("exportIcs")} open={confirmExport} onClose={() => setConfirmExport(false)}
        footer={<>
          <Button onClick={() => setConfirmExport(false)}>{t("cancel")}</Button>
          <Button variant="primary" disabled={action.busy} onClick={() =>
            action.run(async () => {
              const file = await api.exportInterviews();
              if (file) toast(t("exported"), { tone: "good", detail: file });
            }, () => setConfirmExport(false))
          }>{t("exportIcs")}</Button>
        </>}>
        <p>{t("boardInterviewPrivacy")}</p>
      </Dialog>
      <Dialog title={t("chooseApp")} open={choose} onClose={() => { setChoose(false); setDraft(undefined); }}>
        {draft?.day && <p className="muted">{formatWeekdayDate(draft.day)}</p>}
        <ResourceState queries={[apps]} />
        {apps.data
          ?.filter((a) => !a.archived)
          .map((a) => (
            <button
              className="menu-item w-full"
              key={a.id}
              onClick={() => {
                setChoose(false);
                openApplication(a.id);
              }}
            >
              {a.company} · {a.title}
            </button>
          ))}
        <Button onClick={() => setScreen("board")}>{t("openBoard")}</Button>
      </Dialog>
      {applicationId && (
        <ApplicationDrawer
          applicationId={applicationId}
          draft={draft}
          onClose={() => { setDraft(undefined); openApplication(null); }}
        />
      )}
    </section>
  );
}
