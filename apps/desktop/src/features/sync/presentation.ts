import { getActiveLocale, t } from "@/lib/i18n";
import type { AppSettings, JobSource } from "@/lib/system";

const copy = {
  archive: ["Архив", "Snapshot"],
  notConfirmed: ["Не подтверждена", "Unconfirmed"],
  archivedListing: ["Из офлайн-архива. Источник ещё не подтвердил эту вакансию.", "From the offline snapshot. The source hasn’t confirmed this job yet."],
  stale: ["Не проверена", "Unverified"],
  archiveHint: ["Без подтверждения источников", "Not confirmed by sources"],
  closed: ["Закрыта", "Closed"],
  withStale: ["Включая непроверенные", "Include unverified"],
  firstSync: ["Загрузите вакансии из источников", "Fetch jobs from your sources"],
  firstSyncHint: ["Библиотека пока пуста. Выберите источники или запустите разовое обновление.", "Your library is empty. Choose sources or run a one-time sync."],
  waiting: ["Загружаем вакансии из выбранных источников…", "Fetching jobs from your enabled sources…"],
  manual: ["Только вручную", "Manual only"],
  next: ["Следующее обновление", "Next sync"],
  attempt: ["Последняя попытка", "Last attempt"],
  updates: ["Изменено", "Updated"],
  ready: ["Можно обновить после", "Available after"],
  active: ["Подтверждено", "Confirmed"],
  failedAlerts: ["Вакансии обновлены, но проверка уведомлений не завершилась. Повторите её во входящих.", "Jobs synced, but the alert check failed. Retry it from Inbox."],
  cooldown: ["Jobicy можно обновлять раз в час. Сохранённые данные доступны офлайн.", "Jobicy refreshes at most hourly. Saved data remains available offline."],
  noSources: ["Включите источник в настройках, чтобы получить вакансии.", "Enable a source in settings to fetch jobs."],
  scope: ["Обновляются только включённые источники, пока приложение открыто. Проверяйте вакансии без подтверждения более 14 дней, а для Himalayas — более суток.", "Only enabled sources sync while the app is open. Jobs unconfirmed for 14 days are flagged for review (24 hours for Himalayas)."],
  minutes: ["мин", "min"],
  onboardingSchedule: [
    "Загрузить вакансии сейчас, затем проверять раз в {interval}, пока приложение открыто. Учитываются лимиты источников.",
    "Check now and every {interval} while the app is open, subject to each source’s limits.",
  ],
  scheduleLimits: [
    "В заданный интервал проверяем, какие источники уже можно обновить. У каждого свой лимит частоты.",
    "The schedule checks which sources are due. Each source keeps its own minimum sync interval.",
  ],
  autoConsent: ["Только пока приложение открыто. Поиск и резюме не отправляются источникам.", "Only while the app is open. Searches and résumés aren’t sent to job sources."],
  jobicy: ["Jobicy: публикации за 7 дней с задержкой 3 часа. Проверяем не чаще раза в час.", "Jobicy: a 7-day feed with a 3-hour publication delay. Refreshes at most once an hour."],
  localCheck: ["Проверить сохранённые поиски по локальной библиотеке", "Check saved searches against the local library"],
  alertsCap: ["Показаны последние 200 совпадений", "Showing the latest 200 matches"],
  alertsHint: ["Новые подтверждённые вакансии появятся во входящих после обновления. Расписание работает, пока приложение открыто.", "New confirmed matches appear in Inbox after a sync. Scheduled sync runs while the app is open."],
  noDate: ["Дата не указана", "Date not provided"],
  referenceFx: ["Оценка по справочному курсу, не текущая котировка", "Estimate using reference rates, not a live quote"],
  noneAvailable: ["В библиотеке пока нет источников с вакансиями.", "No sources with jobs in your library yet."],
  sourceError: ["Ошибка источника", "Source error"],
} as const;

export function jobText(key: keyof typeof copy): string {
  return copy[key][getActiveLocale() === "ru" ? 0 : 1];
}

export function onboardingSchedule(settings?: Pick<AppSettings, "syncIntervalMinutes" | "syncIntervalHours">) {
  const interval = settings?.syncIntervalMinutes
    ? settings.syncIntervalMinutes + " " + jobText("minutes")
    : (settings?.syncIntervalHours ?? 6) + " " + t("hours");
  return jobText("onboardingSchedule").replace("{interval}", interval);
}

export function sourceAvailableAfter(
  source: Pick<JobSource, "kind" | "lastAttemptAt" | "lastSuccessAt">,
  now = Date.now(),
): string | null {
  const at = source.lastAttemptAt ?? source.lastSuccessAt;
  if (source.kind !== "jobicy" || !at) return null;
  const next = Date.parse(at) + 3_600_000;
  return next > now ? new Date(next).toISOString() : null;
}
