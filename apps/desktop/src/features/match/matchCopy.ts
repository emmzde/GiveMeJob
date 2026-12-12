import { getActiveLocale } from "@/lib/i18n";

const copy = {
  ru: {
    noData: "Нет общих данных для оценки",
    unscored: "Навыки из вакансии",
    notInProfile: "Нет в профиле",
    otherMatched: "Гибкие навыки и языки · совпали",
    otherMissing: "Гибкие навыки и языки · нет в профиле",
    evidence: { high: "Много данных", medium: "Часть данных есть", low: "Мало данных" },
    weight: "Вес",
    method: "Баллы умножаются на вес и делятся на сумму учтённых весов. Пропуски не снижают результат. Ограничения показаны отдельно. Это не вероятность найма.",
    split: "При наличии обеих групп на профессиональные навыки приходится 85% оценки навыков, на гибкие навыки и языки 15%.",
    checkRegion: "Уточните, можно ли работать удалённо из вашей страны. В вакансии указан регион",
    missingLanguage: "Язык из вакансии не указан в профиле",
    noSalary: "Нет сопоставимой зарплаты за год",
    salary: (job: string, target: string) => `За год: в вакансии ≈ ${job}, ваш минимум ${target}`,
    experience: (own: string, guide: string) => `Ваш стаж: ${own} г. Ориентир по уровню: ${guide} г. Это оценка приложения, а не требование работодателя.`,
    unknownSkills: "Навыки не оценены",
    comparisonNote: "Оценки зависят от полноты данных. Лучший результат отмечен только для сопоставимых вакансий без блокирующих ограничений.",
  },
  en: {
    noData: "No shared data to score",
    unscored: "Skills in this listing",
    notInProfile: "Not in your profile",
    otherMatched: "Soft skills and languages · matched",
    otherMissing: "Soft skills and languages · not in your profile",
    evidence: { high: "More evidence", medium: "Some evidence", low: "Limited evidence" },
    weight: "Weight",
    method: "The score is the sum of weighted ratings divided by the weights used. Missing data does not count against you. Constraints are shown separately. This is not a hiring probability.",
    split: "When both groups are listed, technical and professional skills count for 85% of the skills rating, soft skills and languages for 15%.",
    checkRegion: "Check if remote work from your country is allowed. Listed region",
    missingLanguage: "Language listed in the posting but not in your profile",
    noSalary: "No comparable annual salary",
    salary: (job: string, target: string) => `Annual amount: listing ≈ ${job}, your minimum ${target}`,
    experience: (own: string, guide: string) => `Your experience: ${own} yr. Level guideline: ${guide} yr. This is an app estimate, not a stated employer requirement.`,
    unknownSkills: "Skills not scored",
    comparisonNote: "Scores depend on available data. A best match is highlighted only among comparable jobs without blockers.",
  },
};

export function matchCopy() {
  return copy[getActiveLocale()];
}
