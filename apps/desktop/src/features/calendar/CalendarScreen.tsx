import { useQuery } from "@tanstack/react-query";
import { ChevronLeft, ChevronRight, Download, CalendarPlus } from "lucide-react";
import { useState } from "react";
import { useAppUiStore } from "@/app/store/appUiStore";
import { toast } from "@/app/store/toastStore";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { ResourceState } from "@/components/ui/resource";
import { ApplicationDrawer } from "@/features/board/ApplicationDrawer";
import { useApplications } from "@/features/board/hooks";
import { formatMonth, formatTime, formatWeekdayDate, sameDay } from "@/lib/format";
import { getLocaleTag, t } from "@/lib/i18n";
import { workspaceApi as api, workspaceKeys } from "@/lib/workspace";
import { useAction } from "@/lib/useAction";

export function CalendarScreen() {
  const [month, setMonth] = useState(() => new Date());
  const [choose, setChoose] = useState(false);
  const { applicationId, openApplication, setScreen } = useAppUiStore();
  const apps = useApplications();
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
  const agenda = days.filter((day) => day.date.getMonth() === m && day.items.length);
  const week = new Intl.DateTimeFormat(getLocaleTag(), { weekday: "short" });
  const today = new Date();
  return (
    <section className="screen">
      <header className="screen-header">
        <h1 className="screen-title">{t("navCalendar")}</h1>
        <div className="screen-actions">
          <Button
            disabled={!meetings.data?.length || action.busy}
            onClick={() =>
              action.run(async () => {
                const file = await api.exportInterviews();
                if (file) toast(t("exported"), { tone: "good", detail: file });
              })
            }
          >
            <Download />
            {t("exportIcs")}
          </Button>
          <Button variant="primary" onClick={() => setChoose(true)}>
            <CalendarPlus />
            {t("addInterview")}
          </Button>
        </div>
      </header>
      <div className="screen-body screen-pad">
        <div className="screen-wide">
          <div className="flex items-center gap-2 mb-5">
            <h2 className="subheading mr-auto">{formatMonth(month)}</h2>
            <Button size="sm" onClick={() => setMonth(today)}>
              {t("today")}
            </Button>
            <Button icon size="sm" aria-label={t("prevMonth")} onClick={() => setMonth(new Date(year, m - 1, 1))}>
              <ChevronLeft />
            </Button>
            <Button icon size="sm" aria-label={t("nextMonth")} onClick={() => setMonth(new Date(year, m + 1, 1))}>
              <ChevronRight />
            </Button>
          </div>
          <ResourceState queries={[meetings, reminders]} />
          <div className="calendar-grid panel">
            {days.slice(0, 7).map(({ date }) => (
              <div className="weekday" key={date.getDay()}>
                {week.format(date)}
              </div>
            ))}
            {days.map(({ date, items }) => (
              <div
                className="calendar-cell"
                key={date.getTime()}
                data-outside={m !== date.getMonth()}
                data-today={sameDay(today, date)}
              >
                <span className="day">{date.getDate()}</span>
                {items.map((x) => (
                  <button
                    key={x.id}
                    className="calendar-event"
                    title={x.label + " · " + x.detail}
                    data-kind={x.kind}
                    onClick={() => openApplication(x.app)}
                  >
                    {formatTime(x.at)} {x.label}
                  </button>
                ))}
              </div>
            ))}
          </div>
          <h2 className="subheading">{t("agenda")}</h2>
          {!agenda.length && meetings.data && reminders.data && <p className="muted">{t("noEvents")}</p>}
          <div className="agenda">
            {agenda.map(({ date, items }) => (
              <div key={date.getTime()}>
                <h3 className="agenda-day">{formatWeekdayDate(date)}</h3>
                {items.map((x) => (
                  <button key={x.id} className="agenda-item text-left w-full" onClick={() => openApplication(x.app)}>
                    <span className="agenda-time">{formatTime(x.at)}</span>
                    {x.label}
                    <span className="muted">{x.detail}</span>
                  </button>
                ))}
              </div>
            ))}
          </div>
        </div>
      </div>
      <Dialog title={t("chooseApp")} open={choose} onClose={() => setChoose(false)}>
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
      {applicationId && <ApplicationDrawer applicationId={applicationId} onClose={() => openApplication(null)} />}
    </section>
  );
}
