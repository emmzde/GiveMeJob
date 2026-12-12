import { useState } from "react";
import { ArrowRight } from "lucide-react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { Button } from "@/components/ui/button";
import { createSearchDraft } from "@/features/feed/searchDraft";
import { normalizeSkillLabel } from "@/features/feed/jobPresentation";
import type { GapSkill, SkillGapReport } from "@/lib/career";
import { getActiveLocale, getLocaleTag } from "@/lib/i18n";
import "./learning-practice.css";

const copy = {
  ru: {
    title: "Практика по плану",
    choose: "Навык для практики",
    phase: "Этап",
    scope: "Целевые роли",
    sample: (n: string, total: string) => `Навык упоминается в ${n} из ${total} вакансий выборки.`,
    pair: (skill: string) => `Возьмите за основу знакомый навык: ${skill}. В вакансиях они встречаются вместе.`,
    start: "Выберите две вакансии и выпишите одну общую задачу, для которой нужен этот навык.",
    startSingle: "Найдите в вакансии одну задачу, для которой нужен этот навык.",
    finish: "Сохраните пример работы. Запишите, что сделали сами, как проверили результат и что ещё нужно освоить.",
    browse: "Найти вакансии с этим навыком",
  },
  en: {
    title: "Practice your plan",
    choose: "Skill to practice",
    phase: "Phase",
    scope: "Target roles",
    sample: (n: string, total: string) => `This skill appears in ${n} of ${total} jobs in the sample.`,
    pair: (skill: string) => `Build on ${skill}, a skill in your profile that appears alongside this one.`,
    start: "Pick two job postings and identify a task they have in common that calls for this skill.",
    startSingle: "Identify one task in the posting that calls for this skill.",
    finish: "Save a work sample. Note what you did yourself, how you checked the result and what you still need to learn.",
    browse: "Find jobs using this skill",
  },
};

// Only the evidence comes from the catalog. Exercises are local suggestions,
// not tasks attributed to any employer or promises of a salary increase.
function practiceTask(skill: Pick<GapSkill, "skill" | "category">) {
  const name = normalizeSkillLabel(skill.skill);
  const ru = getActiveLocale() === "ru";
  switch (skill.category) {
    case "data":
    case "database":
    case "ai":
      return ru
        ? `Используйте ${name} на учебном наборе данных. Ответьте на один вопрос и сверьте результат на пяти записях вручную.`
        : `Use ${name} on a sample dataset. Answer one question, then verify the result manually on five records.`;
    case "frontend":
    case "mobile":
    case "design":
      return ru
        ? `Примените ${name} в прототипе одного экрана. Покажите обычное состояние, пустой результат и исправление ошибки.`
        : `Practice ${name} with a one-screen prototype. Show a typical result, an empty state and recovery from an error.`;
    case "qa":
    case "backend":
    case "language":
      return ru
        ? `Используйте ${name} для небольшой функции. Подготовьте три проверки: обычный случай, граничное значение и некорректный ввод.`
        : `Practice ${name} on one small feature. Check a typical case, a boundary value and invalid input.`;
    case "cloud":
    case "devops":
      return ru
        ? `Спроектируйте локальный учебный пример с ${name}. Опишите запуск, проверку результата и возврат к исходному состоянию.`
        : `Design a local exercise using ${name}. Document setup, verification and how to return to the starting state.`;
    case "business":
    case "product":
    case "management":
    case "marketing":
    case "finance":
    case "sales":
      return ru
        ? `Покажите ${name} на вымышленном кейсе: сравните два решения, выберите одно и задайте критерий успеха.`
        : `Demonstrate ${name} in a fictional case: compare two approaches, pick one and define how to measure success.`;
    default:
      return ru
        ? `Покажите применение ${name} на учебном примере: сформулируйте задачу, подготовьте решение и проверьте его по требованиям вакансии.`
        : `Practice ${name} with a small example: define a task, prepare a solution and check it against the posting.`;
  }
}

export function LearningPractice({ gap }: { gap: SkillGapReport }) {
  const [selected, setSelected] = useState<string>();
  const runSearch = useAppUiStore((s) => s.runSearch);
  const step = gap.plan.find((step) => step.skill.skill === selected) ?? gap.plan[0];
  if (!step || !gap.targetJobs) return null;
  const { skill } = step;
  const words = copy[getActiveLocale()];
  const formatter = new Intl.NumberFormat(getLocaleTag());
  const pair = skill.pairsWith[0];
  return (
    <section className="panel learning-practice" aria-label={words.title}>
      <header>
        <h3 className="section-title">{words.title}</h3>
        <select
          aria-label={words.choose}
          className="select"
          value={skill.skill}
          onChange={(e) => setSelected(e.target.value)}
        >
          {gap.plan.map((item) => (
            <option key={item.skill.skill} value={item.skill.skill}>
              {words.phase} {item.phase} · {normalizeSkillLabel(item.skill.skill)}
            </option>
          ))}
        </select>
      </header>
      <div aria-live="polite" aria-atomic="true">
        {gap.targetRoles.length > 0 && <p className="muted">{words.scope}: {gap.targetRoles.join(", ")}</p>}
        <p>{words.sample(formatter.format(skill.jobCount), formatter.format(gap.targetJobs))}</p>
        <ol>
          <li>{skill.jobCount > 1 ? words.start : words.startSingle}</li>
          <li>{practiceTask(skill)} {pair && words.pair(normalizeSkillLabel(pair))}</li>
          <li>{words.finish}</li>
        </ol>
      </div>
      <Button onClick={() => runSearch(createSearchDraft({ skills: [skill.skill] }))}>
        {words.browse}
        <ArrowRight aria-hidden />
      </Button>
    </section>
  );
}
