import { getActiveLocale, t, type MessageKey } from "@/lib/i18n";

const words = {
  ru: {
    textLimit: "Файл достиг лимита в 60 000 символов. Проверьте, все ли разделы попали в разбор.",
    dates: "Проверьте даты: неверные интервалы пропущены. Будущие месяцы не учитываются в стаже.",
    years: "Стаж оценён по датам. Пересекающиеся периоды учтены один раз.",
    languages: "Добавить в профиль язык из резюме",
    languageAction: (name: string) => `Добавить язык: ${name}`,
    transfer: "Новые навыки и роли дополнят список. Заголовок, стаж и уровень заполнятся только в пустых полях.",
    overflow: "Часть значений не перенесена. Лимиты: 5 ролей, 80 навыков, по 100 символов. Проверьте списки перед сохранением.",
    size: "До 15 МБ · нужен выделяемый текст",
    replace: "При следующем импорте самое старое резюме будет удалено.",
    rejected: "Файл до 15 МБ должен содержать хотя бы 40 символов. Для скана сначала распознайте текст.",
  },
  en: {
    textLimit: "The file reached the 60,000-character limit. Check that all sections were included.",
    dates: "Check the dates. Invalid ranges were skipped. Future months do not count as experience.",
    years: "Experience is estimated from dates. Overlapping periods are counted once.",
    languages: "Add a language from your résumé to your profile",
    languageAction: (name: string) => `Add language: ${name}`,
    transfer: "Skills and roles are added to your lists. Headline, experience and level are only filled if empty.",
    overflow: "Some items were skipped. Limits: 5 roles and 80 skills, up to 100 characters each. Check the lists before saving.",
    size: "Up to 15 MB · selectable text required",
    replace: "The next import will remove the oldest résumé.",
    rejected: "Use a file up to 15 MB with at least 40 characters. For a scan, run text recognition first.",
  },
};

export function resumeCopy() {
  return words[getActiveLocale()];
}

export function resumeWarning(code: string): string {
  if (code === "text_limit") return resumeCopy().textLimit;
  if (code === "review_dates") return resumeCopy().dates;
  return t(code as MessageKey) ?? code;
}

export function listValues(raw: string) {
  return raw.split(/[,;\n]/).map((item) => item.trim()).filter(Boolean);
}

// A transfer should never silently truncate an existing draft, even if
// the user is in the middle of correcting its validation errors.
export function mergeProfileList(raw: string, additions: readonly string[], limit: number) {
  const entries = listValues(raw);
  const seen = new Set(entries.map((item) => item.toLowerCase()));
  let skipped = false;
  for (const value of additions.flatMap(listValues)) {
    if (seen.has(value.toLowerCase())) continue;
    if (entries.length >= limit || Array.from(value).length > 100) {
      skipped = true;
      continue;
    }
    seen.add(value.toLowerCase());
    entries.push(value);
  }
  return { text: entries.join(", "), skipped };
}
