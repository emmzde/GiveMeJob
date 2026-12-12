import { useQuery } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState } from "react";
import {
  BriefcaseBusiness,
  ChartNoAxesCombined,
  CircleDollarSign,
  Wallet,
  SlidersHorizontal,
  Target,
  CheckCircle2,
} from "lucide-react";
import { useAppUiStore } from "@/app/store/appUiStore";
import { Button } from "@/components/ui/button";
import { DataTable } from "@/components/ui/data-table";
import { Metric, Ranking, Trend } from "@/components/ui/charts";
import { EmptyState, Tabs } from "@/components/ui/controls";
import { ResourceState } from "@/components/ui/resource";
import {
  careerApi,
  careerKeys,
  type MarketFilter,
  type MarketOverview,
  type SalaryStats,
  type GapSkill,
  type SkillDemand,
} from "@/lib/career";
import { remoteModeSchema, senioritySchema, type Seniority, type RemoteMode, type EmploymentType } from "@/lib/catalog";
import { createSearchDraft } from "@/features/feed/searchDraft";
import { LearningPractice } from "@/features/profile/LearningPractice";
import { Evidence, ResultSources, SalarySample, SourcesAction } from "./Evidence";
import {
  remoteModeLabels,
  seniorityLabels,
  employmentTypeLabels,
  formatSourceLabel,
} from "@/features/feed/searchLabels";
import { formatNumber as num, formatPercent as pct } from "@/lib/format";
import { t, tf, type MessageKey } from "@/lib/i18n";
import { getProfile, profileQueryKey } from "@/lib/profile";

const tabs = ["market", "salaries", "skills", "plan", "report"] as const;
type Tab = (typeof tabs)[number];
const empty: MarketFilter = { role: "", skills: [], locations: [], remoteModes: [], seniorities: [] };
const amount = (v: number) => "$" + num(Math.round(v));
const split = (value: string) =>
  value
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);

function Filters({ filter, apply }: { filter: MarketFilter; apply: (v: MarketFilter) => void }) {
  const [expanded, set] = useState(false);
  const [revision, setRevision] = useState(0);
  const additional = [
    ...filter.skills,
    ...filter.locations,
    ...filter.remoteModes.map((mode) => remoteModeLabels[mode]),
    ...filter.seniorities.map((level) => seniorityLabels[level]),
  ];
  return (
    <form
      className="market-query grid gap-3"
      key={revision}
      onReset={() => {
        apply(empty);
        set(false);
        // Remount native form controls so resetting also clears defaults from a previous tab.
        setRevision((value) => value + 1);
      }}
      onSubmit={(e) => {
        e.preventDefault();
        const d = new FormData(e.currentTarget);
        const days = Number(d.get("days"));
        apply({
          role: String(d.get("role")).trim(),
          skills: split(String(d.get("skills"))),
          locations: split(String(d.get("locations"))),
          remoteModes: d.getAll("modes").map((v) => remoteModeSchema.parse(v)),
          seniorities: d.getAll("levels").map((v) => senioritySchema.parse(v)),
          postedWithinDays: days || undefined,
        });
      }}
    >
      <div className="market-filters flex gap-2 items-center">
        <input
          className="input flex-1"
          type="search"
          name="role"
          maxLength={120}
          defaultValue={filter.role}
          placeholder={t("searchPlaceholder")}
          aria-label={t("jobTitle")}
        />
        <select className="select" aria-label={t("period")} name="days" defaultValue={filter.postedWithinDays ?? 0}>
          <option value={0}>{t("postedAnyTime")}</option>
          {[7, 30, 90, 180, 365].map((days) => (
            <option key={days} value={days}>
              {tf("postedWithinChip", { days })}
            </option>
          ))}
        </select>
        <Button aria-expanded={expanded} aria-controls="market-criteria" onClick={() => set(!expanded)}>
          <SlidersHorizontal />
          {t("filters")}
          {additional.length > 0 && <span className="market-count">{additional.length}</span>}
        </Button>
        <Button type="submit" variant="primary">
          {t("filtersApply")}
        </Button>
        <Button variant="ghost" type="reset">
          {t("clear")}
        </Button>
      </div>
      {!expanded && additional.length > 0 && (
        <div className="chips market-criteria-summary">
          {additional.map((label, index) => (
            <button type="button" className="chip" key={index} onClick={() => set(true)}>
              {label}
            </button>
          ))}
        </div>
      )}
      <div id="market-criteria" hidden={!expanded}>
        <div className="panel p-4 grid gap-3">
          <div className="grid grid-cols-2 gap-3">
            <label className="field">
              {t("skills")}
              <input
                className="input"
                placeholder="Python, SQL"
                name="skills"
                defaultValue={filter.skills.join(", ")}
              />
            </label>
            <label className="field">
              {t("location")}
              <input
                className="input"
                placeholder="Germany, Spain"
                name="locations"
                defaultValue={filter.locations.join(", ")}
              />
            </label>
          </div>
          <fieldset className="market-group">
            <legend>{t("workMode")}</legend>
            {remoteModeSchema.options.map((v) => (
              <label key={v} className="check">
                <input defaultChecked={filter.remoteModes.includes(v)} type="checkbox" name="modes" value={v} />
                {remoteModeLabels[v]}
              </label>
            ))}
          </fieldset>
          <fieldset className="market-group">
            <legend>{t("seniority")}</legend>
            {senioritySchema.options.map((v) => (
              <label key={v} className="check">
                <input defaultChecked={filter.seniorities.includes(v)} type="checkbox" name="levels" value={v} />
                {seniorityLabels[v]}
              </label>
            ))}
          </fieldset>
        </div>
      </div>
    </form>
  );
}

function Overview({ m, filter }: { m: MarketOverview; filter: MarketFilter }) {
  const run = useAppUiStore((s) => s.runSearch);
  const modes = m.workModes.map((x) => ({ ...x, key: remoteModeLabels[x.key as RemoteMode] ?? x.key }));
  return (
    <>
      <div className="metrics">
        <Metric
          icon={<BriefcaseBusiness />}
          label={t("jobs")}
          value={num(m.total)}
          detail={filter.role || t("postedAnyTime")}
        />
        <Metric
          icon={<Wallet />}
          label={t("withSalary")}
          value={num(m.withSalary)}
          detail={pct(m.withSalary / m.total) + " · " + tf("marketSalaryN", { count: num(m.withSalary), total: num(m.total) })}
        />
        <Metric
          icon={<CircleDollarSign />}
          label={t("medianSalary")}
          value={m.salary ? amount(m.salary.median) : "—"}
          detail={m.salary ? t("marketPlanEstimate") + " · " + t("perYearUsd") : t("noSample")}
        />
      </div>
      {m.weekly.length > 0 && (
        <Trend label={t("weeklyJobs")} data={m.weekly.map((week) => ({
          ...week, weekStart: week.weekStart.slice(0, 10) + "T00:00:00",
        }))} />
      )}
      <div className="report-grid">
        <Ranking label={t("workMode")} items={modes} />
        <Ranking
          label={t("employment")}
          items={m.employmentTypes.map((x) => ({ ...x, key: employmentTypeLabels[x.key as EmploymentType] ?? x.key }))}
        />
        <Ranking
          label={t("skillsDemand")}
          items={m.skills.slice(0, 8).map((x) => ({ key: x.skill, count: x.count }))}
          select={(skill) =>
            run(createSearchDraft({ ...filter, text: filter.role, skills: [skill] }))
          }
        />
        <Ranking label={t("sources")} items={m.sources.map((s) => ({ ...s, key: formatSourceLabel(s.key) }))} />
        <Ranking
          label={t("companies")}
          items={m.topCompanies}
          select={(company) => run(createSearchDraft({ ...filter, text: filter.role, companies: [company] }))}
        />
        <Ranking
          label={t("jobTitle")}
          items={m.topTitles}
          select={(text) => run(createSearchDraft({ ...filter, text }))}
        />
        <Ranking
          label={t("seniority")}
          items={m.bySeniority.map((x) => ({ ...x, key: seniorityLabels[x.key as Seniority] ?? x.key }))}
        />
        <Ranking
          label={t("country")}
          items={m.byCountry}
          select={(location) => run(createSearchDraft({ ...filter, text: filter.role, locations: [location] }))}
        />
      </div>
    </>
  );
}

function Salary({ s, count, total }: { s: SalaryStats | null; count?: number; total: number }) {
  if (!s) return (
    <p className="callout">
      {count !== undefined && tf("marketSalaryN", { count: num(count), total: num(total) }) + ". "}
      <span>{t("noSample")}</span>
    </p>
  );
  const left = (n: number) => (100 * (n - s.p10)) / Math.max(s.p90 - s.p10, 1);
  return (
    <>
      <section className="panel report-card salary-report grid gap-4">
        <h3>
          {t("salaries")} · {t("perYearUsd")}
        </h3>
        <div className="stat-strip">
          {[
            ["P10", s.p10],
            ["P25", s.p25],
            [t("median"), s.median],
            ["P75", s.p75],
            ["P90", s.p90],
            [t("mean"), s.mean],
            [t("sample"), s.sampleSize],
          ].map(([k, v]) => (
            <div key={k} data-median={k === t("median")}>
              <p className="stat-label">{k}</p>
              <div className="stat-value">{k === t("sample") ? num(Number(v)) : amount(Number(v))}</div>
            </div>
          ))}
        </div>
        <div className="range-chart" aria-hidden>
          <div className="whisker w-full" />
          <div className="box" style={{ left: left(s.p25) + "%", width: left(s.p75) - left(s.p25) + "%" }} />
          <div className="median" style={{ left: left(s.median) + "%" }} />
        </div>
        <p className="muted">{t("salaryNormalizedHint")}</p>
      </section>
      <div className="report-grid">
        <Ranking label={t("salarySources")} items={s.sources.map((source) => ({
          ...source, key: formatSourceLabel(source.key),
        }))} />
        <Ranking label={t("currency")} items={s.currencies} />
      </div>
    </>
  );
}

function ShareCell({ value }: { value: number }) {
  return (
    <span className="share-cell">
      <span aria-hidden>
        <i style={{ width: value * 100 + "%" }} />
      </span>
      {pct(value)}
    </span>
  );
}

function Demand({ label, items }: { label: string; items: SkillDemand[] }) {
  return (
    <section className="panel report-card">
      <h3>{label}</h3>
      <DataTable
        rows={items}
        label={label}
        rowKey={(s) => s.skill}
        columns={[
          { label: t("skills"), value: (s) => s.skill },
          { label: t("jobs"), numeric: true, value: (s) => s.count, render: (s) => num(s.count) },
          {
            label: t("share"),
            numeric: true,
            value: (s) => s.share,
            render: (s) => <ShareCell value={s.share} />,
          },
          {
            label: tf("postedWithinChip", { days: 30 }),
            numeric: true,
            value: (s) => s.recentShare,
            render: (s) => (s.recentShare === null ? "—" : pct(s.recentShare)),
          },
        ]}
      />
      {!items.length && <p className="muted">{t("unknown")}</p>}
    </section>
  );
}

function Market({ tab, filter }: { tab: Tab; filter: MarketFilter }) {
  const query = useQuery({ queryKey: careerKeys.market(filter), queryFn: () => careerApi.marketOverview(filter) });
  const m = query.data;
  if (!m) return <ResourceState queries={[query]} />;
  if (!m.total) {
    const filtered = !!(filter.role || filter.postedWithinDays || filter.skills.length || filter.locations.length ||
      filter.remoteModes.length || filter.seniorities.length);
    return (
      <EmptyState title={t(filtered ? "empty" : "marketNoJobs")} actions={<SourcesAction />}>
        {t(filtered ? "emptyHint" : "marketNoJobsHint")}
      </EmptyState>
    );
  }
  const evidence = (
    <Evidence
      sample={m.evidence}
      total={m.total}
      generatedAt={m.generatedAt}
      sources={m.sources.filter((source) => source.count > 0).map((source) => source.key)}
    />
  );
  if (tab === "market") return (
    <>
      {evidence}
      <Overview m={m} filter={filter} />
    </>
  );
  if (tab === "salaries")
    return (
      <>
        {evidence}
        <Salary s={m.salary} count={m.withSalary} total={m.total} />
        <div className="report-grid">
          {(
            [
              ["seniority", m.bySeniority],
              ["country", m.byCountry],
            ] as const
          ).map(([key, items]) => (
            <section key={key} className="panel report-card">
              <DataTable
                rows={items}
                label={t(key)}
                rowKey={(x) => x.key}
                columns={[
                  {
                    label: t(key),
                    value: (x) => (key === "seniority" ? (seniorityLabels[x.key as Seniority] ?? x.key) : x.key),
                  },
                  {
                    label: t("sample"),
                    numeric: true,
                    value: (x) => x.sampleSize ?? x.salary?.sampleSize ?? null,
                    render: (x) => <SalarySample stats={x.salary} count={x.sampleSize} />,
                  },
                  {
                    label: t("median"),
                    numeric: true,
                    value: (x) => x.salary?.median ?? null,
                    render: (x) => (x.salary ? amount(x.salary.median) : "—"),
                  },
                ]}
              />
            </section>
          ))}
        </div>
      </>
    );
  return (
    <>
      {evidence}
      {m.recentJobs !== undefined && (
        <p className="evidence-note">{tf("marketRecentScope", { count: num(m.recentJobs) })}</p>
      )}
      <div className="report-grid items-start">
        <Demand items={m.skills} label={t("hard_skills")} />
        <Demand items={m.softSkills} label={t("matchSoftSkills")} />
      </div>
    </>
  );
}

function Gap({ skill: s }: { skill: GapSkill }) {
  return (
    <div className="setting-row">
      <div className="setting-text">
        <strong>{s.skill}</strong>
        <p className="setting-description">{s.pairsWith.join(", ")}</p>
        {s.salaryPremium !== null && (
          <p className="setting-description">
            {t("salary_premium")} {pct(s.salaryPremium)} · n = {num(s.salarySample)}
            {s.comparisonSample !== undefined && " / " + num(s.comparisonSample)}
          </p>
        )}
      </div>
      <span className="tabular">
        {num(s.jobCount)} · {pct(s.share)}
      </span>
    </div>
  );
}

function Personal({ plan }: { plan: boolean }) {
  const profile = useQuery({ queryKey: profileQueryKey, queryFn: getProfile });
  const query = useQuery({
    queryKey: careerKeys.report(profile.data?.version ?? null),
    queryFn: careerApi.careerReport,
    enabled: !!profile.data,
  });
  const { setScreen, openStudio } = useAppUiStore();
  if (profile.data === null || query.data === null)
    return (
      <EmptyState
        title={t("matchNeedsProfileShort")}
        actions={<Button onClick={() => setScreen("profile")}>{t("matchFillProfile")}</Button>}
      >
        {t("forYouNoProfileHint")}
      </EmptyState>
    );
  const r = query.data;
  if (!r) return <ResourceState queries={[profile, query]} />;
  const g = r.gap;
  if (!g.targetJobs && (plan || !r.roleFits.length)) return (
    <EmptyState title={t("forYouEmpty")} actions={
      <>
        <Button onClick={() => setScreen("profile")}>{t("editProfile")}</Button>
        <SourcesAction />
      </>
    }>
      {t("forYouEmptyHint")} {t("marketNoJobsHint")}
    </EmptyState>
  );
  const coverageAvailable = g.coverageSample !== 0 && g.targetJobs > 0;
  const hasPremium = [...g.strengths, ...g.gaps].some((skill) => skill.salaryPremium !== null);
  return (
    <>
      <div className="personal-header flex flex-wrap items-center gap-3">
        <h2 className="section-title">{g.targetRoles.join(", ") || t("profile")}</h2>
        <Button className="ml-auto" onClick={() => setScreen("profile")}>
          {t("editProfile")}
        </Button>
        <Button variant="emmy" onClick={() => openStudio("outlook")}>
          {t("studioOutlook")} · Emmy
        </Button>
      </div>
      {g.targetJobs > 0 && (
        <Evidence sample={g.evidence} total={g.targetJobs} generatedAt={g.generatedAt} />
      )}
      {!g.targetJobs && r.roleFits.length > 0 && <ResultSources />}
      <div className="metrics">
        <Metric icon={<BriefcaseBusiness />} label={t("jobs")} value={num(g.targetJobs)} />
        <Metric icon={<Target />} label={t("coverage")} value={coverageAvailable ? pct(g.coverageNow) : "—"} />
        <Metric
          icon={<CheckCircle2 />}
          label={t("afterPlan")}
          value={coverageAvailable && g.plan.some((x) => x.phase === 1) ? pct(g.coverageAfterPlan) : "—"}
          detail={t("marketPlanEstimate")}
        />
      </div>
      {g.coverageSample !== undefined && (
        <p className="evidence-note">{coverageAvailable
          ? tf("marketCoverageScope", { count: num(g.coverageSample) })
          : t("marketNoTech")}</p>
      )}
      {plan ? (
        <>
          <LearningPractice gap={g} />
          {hasPremium && (
            <div className="evidence-note flex items-center gap-2">
              <span>{t("marketPremiumScope")} {t("salarySources")}:</span>
              <SalarySample stats={r.salaryForTarget} count={g.salarySample} />
            </div>
          )}
          {[1, 2, 3].map((phase) => {
            const steps = g.plan.filter((x) => x.phase === phase);
            return steps.length ? (
              <section key={phase} className="panel report-card">
                <h3>
                  {t("phase")} {phase}
                </h3>
                {steps.map((x) => (
                  <div className="plan-step" key={x.skill.skill}>
                    <span className="badge">{t(x.reason as MessageKey) ?? x.reason}</span>
                    <Gap skill={x.skill} />
                  </div>
                ))}
              </section>
            ) : null;
          })}
          <div className="report-grid">
            {(
              [
                ["strengths", g.strengths],
                ["missing", g.gaps],
              ] as const
            ).map(([key, list]) => (
              <section className="panel report-card" key={key}>
                <h3>{t(key)}</h3>
                {list.length ? list.map((s) => <Gap skill={s} key={s.skill} />) : "—"}
              </section>
            ))}
          </div>
        </>
      ) : (
        <>
          <section className="panel report-card">
            <h3>{t("roleFits")}</h3>
            <p className="evidence-note">{t("marketFitsScope")}</p>
            {r.roleFits.length ? (
              <DataTable
                label={t("roleFits")}
                rows={r.roleFits}
                rowKey={(role) => role.title}
                columns={[
                  { label: t("jobTitle"), value: (role) => role.title },
                  { label: t("jobs"), value: (role) => role.jobCount, numeric: true, render: (role) => num(role.jobCount) },
                  {
                    label: t("fitShare"),
                    value: (role) => role.fitShare,
                    numeric: true,
                    render: (role) => <ShareCell value={role.fitShare} />,
                  },
                  {
                    label: t("sample"),
                    numeric: true,
                    value: (role) => role.sampleSize ?? role.salary?.sampleSize ?? null,
                    render: (role) => <SalarySample stats={role.salary} count={role.sampleSize} />,
                  },
                  {
                    label: t("medianSalary"),
                    value: (role) => role.salary?.median ?? null,
                    numeric: true,
                    render: (role) => role.salary ? amount(role.salary.median) : "—",
                  },
                ]}
              />
            ) : (
              <p>{t("forYouEmptyHint")}</p>
            )}
          </section>
          {r.expectedSalaryPercentile != null && (
            <div className="callout">
              {t("salaryPercentile")} {pct(r.expectedSalaryPercentile)}
            </div>
          )}
          {g.targetJobs > 0 && <Salary s={r.salaryForTarget} count={g.salarySample} total={g.targetJobs} />}
        </>
      )}
    </>
  );
}

export function InsightsScreen() {
  const [tab, setTab] = useState<Tab>("market");
  const [filter, apply] = useState(empty);
  const personal = tab === "plan" || tab === "report";
  const previousTab = useRef(tab);
  const report = useRef<HTMLDivElement>(null);

  // Do not re-key the report or search controls: tab motion must not reset a
  // draft, interrupt a request, or force a new subscription to the same data.
  useLayoutEffect(() => {
    const previous = previousTab.current;
    previousTab.current = tab;
    if (
      previous === tab || !report.current?.animate ||
      window.matchMedia?.("(prefers-reduced-motion: reduce)").matches
    ) return;
    const x = tabs.indexOf(tab) > tabs.indexOf(previous) ? 15 : -15;
    const motion = report.current.animate(
      [{ opacity: .35, transform: `translateX(${x}px)` }, { opacity: 1, transform: "translateX(0)" }],
      { duration: 305, easing: "cubic-bezier(.18,.8,.21,1)" },
    );
    return () => motion.cancel();
  }, [tab]);
  return (
    <section className="screen insights-screen">
      <header className="screen-header">
        <ChartNoAxesCombined size={18} />
        <h1 className="screen-title">{t("navInsights")}</h1>
      </header>
      <Tabs<Tab>
        label={t("navInsights")}
        options={tabs.map((value) => ({ value, label: t(value) }))}
        value={tab}
        onChange={setTab}
      />
      <div className="screen-body screen-pad">
        <div className="screen-wide report-stack">
          {!personal && <Filters filter={filter} apply={apply} />}
          <div className="report-content" ref={report}>
            {personal ? <Personal plan={tab === "plan"} /> : <Market tab={tab} filter={filter} />}
          </div>
        </div>
      </div>
    </section>
  );
}
