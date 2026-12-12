import { getActiveLocale, getLocaleTag, t } from "@/lib/i18n";

const DAY_MS = 86_400_000;

function cached<T>(factory: (locale: string) => T): () => T {
  const byLocale = new Map<string, T>();
  return () => {
    const locale = getLocaleTag();
    let value = byLocale.get(locale);
    if (value === undefined) {
      value = factory(locale);
      byLocale.set(locale, value);
    }
    return value;
  };
}

const numberFormat = cached((locale) => new Intl.NumberFormat(locale));
const compactFormat = cached((locale) => new Intl.NumberFormat(locale, { notation: "compact", maximumFractionDigits: 1 }));
const percentFormat = cached((locale) => new Intl.NumberFormat(locale, { style: "percent", maximumFractionDigits: 0 }));
const relativeFormat = cached((locale) => new Intl.RelativeTimeFormat(locale, { numeric: "auto", style: "short" }));
const dateFormat = cached((locale) => new Intl.DateTimeFormat(locale, { day: "numeric", month: "short", year: "numeric" }));
const shortDateFormat = cached((locale) => new Intl.DateTimeFormat(locale, { day: "numeric", month: "short" }));
const weekdayDateFormat = cached((locale) => new Intl.DateTimeFormat(locale, { weekday: "long", day: "numeric", month: "long" }));
const timeFormat = cached((locale) => new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit" }));
const dateTimeFormat = cached(
  (locale) => new Intl.DateTimeFormat(locale, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }),
);
const monthFormat = cached((locale) => new Intl.DateTimeFormat(locale, { month: "long", year: "numeric" }));

export function parseDate(value: string | null | undefined): Date | null {
  if (!value) return null;
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? null : date;
}

export const formatNumber = (value: number) => numberFormat().format(value);
export const formatCompact = (value: number) => compactFormat().format(value);
export const formatPercent = (share: number) => percentFormat().format(share);

export function formatDate(value: string | null | undefined): string | null {
  const date = parseDate(value);
  return date ? dateFormat().format(date) : null;
}
export function formatShortDate(value: string | Date | null | undefined): string | null {
  const date = value instanceof Date ? value : parseDate(value);
  return date ? shortDateFormat().format(date) : null;
}
export function formatWeekdayDate(date: Date): string {
  return weekdayDateFormat().format(date);
}
export function formatTime(value: string | Date): string {
  const date = value instanceof Date ? value : new Date(value);
  return timeFormat().format(date);
}
export function formatDateTime(value: string | null | undefined): string | null {
  const date = parseDate(value);
  return date ? dateTimeFormat().format(date) : null;
}
export function formatMonth(date: Date): string {
  const label = monthFormat().format(date);
  return label.charAt(0).toLocaleUpperCase(getLocaleTag()) + label.slice(1);
}

/** "3 min ago", "yesterday", "in 2 days" — or an absolute date beyond a month. */
export function formatRelative(value: string | null | undefined, now: number = Date.now()): string | null {
  const date = parseDate(value);
  if (!date) return null;
  const diff = date.getTime() - now;
  const abs = Math.abs(diff);
  if (abs < 45_000) return t("justNow");
  if (abs < 3_600_000) return relativeFormat().format(Math.round(diff / 60_000), "minute");
  if (abs < DAY_MS) return relativeFormat().format(Math.round(diff / 3_600_000), "hour");
  if (abs < 30 * DAY_MS) return relativeFormat().format(Math.round(diff / DAY_MS), "day");
  return dateFormat().format(date);
}

/** Compact age for dense lists: "4h", "3d", "5w", "Mar 2024". */
export function formatAge(value: string | null | undefined, now: number = Date.now()): string | null {
  const date = parseDate(value);
  if (!date) return null;
  const diff = now - date.getTime();
  // A future date from a provider is not a publication a minute ago.
  if (diff < 0) return dateFormat().format(date);
  const ru = getActiveLocale() === "ru";
  if (diff < 3_600_000) return ru ? `${Math.max(1, Math.round(diff / 60_000))} мин` : `${Math.max(1, Math.round(diff / 60_000))}m`;
  if (diff < DAY_MS) return ru ? `${Math.round(diff / 3_600_000)} ч` : `${Math.round(diff / 3_600_000)}h`;
  if (diff < 14 * DAY_MS) return ru ? `${Math.round(diff / DAY_MS)} д` : `${Math.round(diff / DAY_MS)}d`;
  if (diff < 70 * DAY_MS) return ru ? `${Math.round(diff / (7 * DAY_MS))} нед` : `${Math.round(diff / (7 * DAY_MS))}w`;
  return shortDateFormat().format(date);
}

export function daysSince(value: string | null | undefined, now: number = Date.now()): number | null {
  const date = parseDate(value);
  return date ? Math.floor((now - date.getTime()) / DAY_MS) : null;
}

export function formatUsdYear(value: number): string {
  if (value >= 1000) return `$${formatNumber(Math.round(value / 1000))}k`;
  return `$${formatNumber(Math.round(value))}`;
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${formatNumber(Math.round(bytes / 1024))} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
}

/** Russian-aware plural: pick(one, few, many) by count. */
export function plural(count: number, forms: { one: string; few: string; many: string; other?: string }): string {
  if (getActiveLocale() === "en") return count === 1 ? forms.one : (forms.other ?? forms.many);
  const mod10 = count % 10;
  const mod100 = count % 100;
  if (mod10 === 1 && mod100 !== 11) return forms.one;
  if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) return forms.few;
  return forms.many;
}

export function toLocalInputValue(date: Date): string {
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

export function startOfDay(date: Date): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate());
}

export function sameDay(left: Date, right: Date): boolean {
  return left.getFullYear() === right.getFullYear() && left.getMonth() === right.getMonth() && left.getDate() === right.getDate();
}
