import { sourceAvailableAfter } from "@/features/sync/presentation";
import { getActiveLocale } from "@/lib/i18n";
import type { JobSource } from "@/lib/system";

const words = {
  feeds: ["Публичные API", "Public feeds"],
  boards: ["Доски работодателей", "Employer boards"],
  boardsHint: ["Одна ссылка — один работодатель. Поддерживаются Greenhouse, Lever и Ashby.", "Each link adds a single employer on Greenhouse, Lever or Ashby."],
  legacy: ["Другие источники", "Other sources"],
  count: ["Включено", "Enabled"],
  empty: ["Нет подключённых источников. Добавьте доску работодателя.", "No sources configured. Add an employer board."],
  pending: ["Не проверен", "Not checked"],
  off: ["Выключен", "Off"],
  ok: ["Обновлён", "Synced"],
  failed: ["Ошибка", "Failed"],
  refresh: ["Обновить только", "Sync only"],
  details: ["Подробнее об источнике", "Source details"],
  incomplete: ["Не завершено", "Incomplete"],
  lastBatch: ["Получено", "Last batch"],
  active: ["Актуальные", "Confirmed open"],
  stale: ["Нужна проверка", "Unconfirmed"],
  ready: ["Доступно с", "Available from"],
  cooldown: ["Пока действует ограничение частоты обновлений.", "These sources are still on cooldown."],
  board: ["Доска одного работодателя", "One employer’s board"],
  window: ["Публикации за ограниченный период", "Rolling publication window"],
  sample: ["Часть каталога, не все вакансии", "Partial catalog, not every posting"],
  jobicy: ["Удалённо · публикации за 7 дней · раз в час", "Remote · last 7 days · hourly limit"],
  himalayas: ["Удалённо · раз в 2 часа", "Remote · every 2 hours at most"],
  remoteok: ["Удалённо · раз в час", "Remote · hourly limit"],
  jobtech: ["Швеция · в основном на шведском · не чаще раза в 15 мин", "Sweden · mostly in Swedish · 15 min minimum interval"],
  remotive: ["Удалённо · задержка 24 ч · раз в 6 часов", "Remote · 24h delay · every 6 hours at most"],
  trudvsem: ["Россия · до 300 вакансий, изменённых за 72 ч · не чаще раза в 6 ч", "Russia · up to 300 jobs changed in the last 72 hours · 6h minimum interval"],
  trudvsemCredit: [
    "Открытые данные «Работы России» (trudvsem.ru). До трёх страниц по 100 вакансий. Отбор по дате изменения, а не публикации: вакансия могла выйти несколько месяцев назад.",
    "Open data from Работа России (trudvsem.ru). Up to three pages of 100 jobs, selected by the date last changed. Jobs may have been published months ago.",
  ],
  jobicyCredit: ["Отклик по ссылке Jobicy. Исчезновение из недельной ленты не означает закрытие.", "Apply through Jobicy. Leaving its seven-day feed does not imply a job has closed."],
  himalayasCredit: ["Дата означает обновление вакансии на Himalayas. Отклик только по ссылке сервиса. Не передавайте объявления третьим лицам.", "Dates indicate updates on Himalayas. Use the supplied application link. Do not share listings with third parties."],
  remoteokCredit: ["Первоисточник и ссылка для перехода — Remote OK.", "Credit and original posting link: Remote OK."],
  jobtechCredit: [
    "Вакансии Platsbanken публикует служба занятости Швеции Arbetsförmedlingen. Лицензия CC0. За обновление загружаем до 20 страниц, не более одного запроса в секунду.",
    "Platsbanken jobs from Arbetsförmedlingen, Sweden’s public employment service. License: CC0. Up to 20 pages per sync, at most one request per second.",
  ],
  remotiveCredit: ["Ссылка ведёт на Remotive. Не пересылайте объявления на другие сайты вакансий.", "Links lead to Remotive. Do not repost these jobs to third-party sites."],
  rights: ["Публичная ссылка не заменяет разрешение работодателя. Подключайте только доски, с которыми вправе работать.", "A public link is not permission. Only connect boards you have permission to use."],
  consent: ["У меня есть право получать и хранить эти вакансии.", "I have permission to retrieve and store these jobs."],
  enable: ["Включить источник", "Enable source"],
  remove: ["Удалить доску?", "Remove board?"],
  removeHint: ["Обновления прекратятся. Вакансии с этой доски будут помечены как закрытые.", "Sync will stop and jobs from this board will be marked closed."],
  verify: ["Проверить и добавить", "Check and add"],
  probe: ["Проверка отправит запрос к сервису и включит доску. Сами вакансии загрузятся при обновлении.", "Checking contacts the provider and enables this board. Jobs download on sync."],
  invalid: ["Укажите HTTPS-ссылку на доску работодателя, а не на отдельную вакансию.", "Use the employer’s HTTPS board URL, not a single job link."],
  unavailable: ["Доска не ответила. Проверьте адрес и подключение к интернету.", "Couldn’t verify the board. Check the address and your connection."],
  duplicate: ["Эта доска уже есть в списке. Включите её там.", "This board is already in the list. Enable it there."],
  added: ["Доска добавлена", "Board added"],
  network: ["Не удалось подключиться. Проверьте сеть.", "Could not connect. Check your network."],
  not_found: ["Источник не найден. Проверьте адрес.", "Source not found. Check its address."],
  invalid_response: ["Источник вернул неожиданные данные.", "The source returned unexpected data."],
  too_large: ["Ответ источника слишком большой.", "The source response is too large."],
  rate_limited: ["Достигнут лимит запросов. Повторите позже.", "Request limit reached. Try again later."],
  partial: ["Получена только часть данных.", "Only part of the data was received."],
  unknown: ["Не удалось получить данные. Повторите позже.", "Could not fetch data. Try again later."],
} as const;

export function sourceText(key: keyof typeof words) {
  return words[key][getActiveLocale() === "ru" ? 0 : 1];
}

const publicFeeds = ["jobicy", "himalayas", "remoteok", "jobtech", "remotive", "trudvsem"] as const;
const boardHosts = {
  "job-boards.greenhouse.io": "greenhouse",
  "boards.greenhouse.io": "greenhouse",
  "jobs.lever.co": "lever",
  "jobs.ashbyhq.com": "ashby",
} as const;

export function provider(kind: string) {
  return publicFeeds.find((name) => name === kind);
}

export function sourceGroup(source: JobSource) {
  if (source.board || ["greenhouse", "lever", "ashby"].includes(source.kind)) return "boards";
  return provider(source.kind) ? "feeds" : "legacy";
}

export function boardLink(input: string) {
  const match = /^https:\/\/([a-z0-9.-]+)\/([a-z0-9][a-z0-9_.-]{0,79})\/?$/iu.exec(input.trim());
  if (!match) return null;
  const host = match[1]!.toLowerCase();
  const name = match[2]!;
  if (!Object.hasOwn(boardHosts, host)) return null;
  const kind = boardHosts[host as keyof typeof boardHosts];
  return { kind, id: kind + ":" + name.toLowerCase(), url: "https://" + host + "/" + name };
}

// Use the desktop service’s cooldown, even after failures. Only fall back to the
// old Jobicy interval when talking to a bridge without the new field.
export function sourceReadyAt(source: JobSource, now: number) {
  if (source.nextEligibleAt === undefined) return sourceAvailableAfter(source, now);
  return source.nextEligibleAt && Date.parse(source.nextEligibleAt) > now ? source.nextEligibleAt : null;
}

export function sourceState(source: JobSource) {
  if (!source.enabled) return "off";
  if (source.lastError) return "failed";
  if (source.lastAttemptAt && (!source.lastSuccessAt || Date.parse(source.lastAttemptAt) > Date.parse(source.lastSuccessAt))) {
    return "incomplete";
  }
  return source.lastSuccessAt ? "ok" : "pending";
}

export function sourceError(code: string) {
  switch (code) {
    case "network": case "not_found": case "invalid_response": case "too_large":
    case "rate_limited": case "partial": return sourceText(code);
    default:
      return /^http_[1-5][0-9]{2}$/u.test(code) ? "HTTP " + code.slice(5) : sourceText("unknown");
  }
}
