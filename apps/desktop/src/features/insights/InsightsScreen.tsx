import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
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
import {
  remoteModeLabels,
  seniorityLabels,
  employmentTypeLabels,
  formatSourceLabel,
} from "@/features/feed/searchLabels";
import { formatNumber as num, formatPercent as pct, formatUsdYear as usd, formatDate } from "@/lib/format";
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
  return (
    <form
      className="grid gap-3"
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
      <div className="flex gap-2 items-center">
        <input
          className="input flex-1"
          type="search"
          name="role"
          maxLength={120}
          defaultValue={filter.role}
          placeholder={t("jobTitle")}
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
        <Button aria-expanded={expanded} onClick={() => set(!expanded)}>
          <SlidersHorizontal />
          {t("filters")}
        </Button>
        <Button type="submit" variant="primary">
          {t("filtersApply")}
        </Button>
        <Button variant="ghost" type="reset" onClick={() => apply(empty)}>
          {t("clear")}
        </Button>
      </div>
      <div hidden={!expanded}>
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
          <div className="flex flex-wrap gap-3">
            {remoteModeSchema.options.map((v) => (
              <label key={v} className="check">
                <input defaultChecked={filter.remoteModes.includes(v)} type="checkbox" name="modes" value={v} />
                {remoteModeLabels[v]}
              </label>
            ))}
          </div>
          <div className="flex flex-wrap gap-3">
            {senioritySchema.options.map((v) => (
              <label key={v} className="check">
                <input defaultChecked={filter.seniorities.includes(v)} type="checkbox" name="levels" value={v} />
                {seniorityLabels[v]}
              </label>
            ))}
          </div>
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
          label={t("totalJobs")}
          value={num(m.total)}
          detail={filter.role || t("freshnessOpenHint")}
        />
        <Metric
          icon={<Wallet />}
          label={t("withSalary")}
          value={num(m.withSalary)}
          detail={tf("salaryShare", { percent: pct(m.withSalary / m.total) })}
        />
        <Metric
          icon={<CircleDollarSign />}
          label={t("medianSalary")}
          value={m.salary ? amount(m.salary.median) : "—"}
          detail={t("perYearUsd")}
        />
      </div>
      <Trend label={t("weeklyJobs")} data={m.weekly} />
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
            run(createSearchDraft({ ...filter, text: filter.role, skills: [...new Set([...filter.skills, skill])] }))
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
        <Ranking label={t("country")} items={m.byCountry} />
      </div>
    </>
  );
}

function Salary({ s }: { s: SalaryStats | null }) {
  if (!s) return <p className="callout">{t("noSample")}</p>;
  const left = (n: number) => (100 * (n - s.p10)) / Math.max(s.p90 - s.p10, 1);
  return (
    <>
      <section className="panel report-card grid gap-4">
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
            <div key={k}>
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
        <Ranking label={t("salarySources")} items={s.sources} />
        <Ranking label={t("currency")} items={s.currencies} />
      </div>
    </>
  );
}

function Demand({ label, items }: { label: string; items: SkillDemand[] }) {
  return (
    <section className="panel report-card">
      <h3>{label}</h3>
      <table className="table">
        <thead>
          <tr>
            <th>{t("skills")}</th>
            <th>{t("jobs")}</th>
            <th>{t("share")}</th>
            <th>{tf("postedWithinChip", { days: 30 })}</th>
          </tr>
        </thead>
        <tbody>
          {items.map((item) => (
            <tr key={item.skill}>
              <td>{item.skill}</td>
              <td>{num(item.count)}</td>
              <td>{pct(item.share)}</td>
              <td>{item.recentShare === null ? "—" : pct(item.recentShare)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {!items.length && <p className="muted">{t("unknown")}</p>}
    </section>
  );
}

function Market({ tab, filter }: { tab: Tab; filter: MarketFilter }) {
  const query = useQuery({ queryKey: careerKeys.market(filter), queryFn: () => careerApi.marketOverview(filter) });
  const m = query.data;
  if (!m) return <ResourceState queries={[query]} />;
  if (!m.total) return <EmptyState title={t("empty")}>{t("emptyHint")}</EmptyState>;
  if (tab === "market") return <Overview m={m} filter={filter} />;
  if (tab === "salaries")
    return (
      <>
        <Salary s={m.salary} />
        <div className="report-grid">
          {(
            [
              ["seniority", m.bySeniority],
              ["country", m.byCountry],
            ] as const
          ).map(([key, items]) => (
            <section key={key} className="panel report-card">
              <table className="table">
                <thead>
                  <tr>
                    <th>{t(key)}</th>
                    <th>{t("sample")}</th>
                    <th>{t("median")}</th>
                  </tr>
                </thead>
                <tbody>
                  {items.map((x) => (
                    <tr key={x.key}>
                      <td>{key === "seniority" ? (seniorityLabels[x.key as Seniority] ?? x.key) : x.key}</td>
                      <td>{x.salary?.sampleSize ?? "—"}</td>
                      <td>{x.salary ? usd(x.salary.median) : "—"}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </section>
          ))}
        </div>
      </>
    );
  return (
    <div className="report-grid items-start">
      <Demand items={m.skills} label={t("hard_skills")} />
      <Demand items={m.softSkills} label={t("matchSoftSkills")} />
    </div>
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
  return (
    <>
      <div className="flex items-center gap-3">
        <h2 className="section-title">{g.targetRoles.join(", ") || t("profile")}</h2>
        <span className="muted">{formatDate(g.generatedAt)}</span>
        <Button className="ml-auto" onClick={() => setScreen("profile")}>
          {t("editProfile")}
        </Button>
        <Button variant="emmy" onClick={() => openStudio("outlook")}>
          {t("studioOutlook")} · Emmy
        </Button>
      </div>
      <div className="metrics">
        <Metric icon={<BriefcaseBusiness />} label={t("totalJobs")} value={num(g.targetJobs)} />
        <Metric icon={<Target />} label={t("coverage")} value={pct(g.coverageNow)} />
        <Metric icon={<CheckCircle2 />} label={t("afterPlan")} value={pct(g.coverageAfterPlan)} />
      </div>
      {!g.targetJobs && <EmptyState title={t("forYouEmpty")}>{t("forYouEmptyHint")}</EmptyState>}
      {plan ? (
        <>
          {[1, 2, 3].map((phase) => {
            const steps = g.plan.filter((x) => x.phase === phase);
            return steps.length ? (
              <section key={phase} className="panel report-card">
                <h3>
                  {t("phase")} {phase}
                </h3>
                {steps.map((x) => (
                  <div key={x.skill.skill}>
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
            {r.roleFits.map((x) => (
              <div key={x.title} className="setting-row">
                <strong className="flex-1">{x.title}</strong>
                {x.jobCount} · {pct(x.fitShare)} · {x.salary ? usd(x.salary.median) : "—"}
              </div>
            ))}
            {!r.roleFits.length && <p>{t("forYouEmptyHint")}</p>}
          </section>
          {r.expectedSalaryPercentile != null && (
            <div className="callout">
              {t("salaryPercentile")} {pct(r.expectedSalaryPercentile)}
            </div>
          )}
          <Salary s={r.salaryForTarget} />
        </>
      )}
    </>
  );
}

export function InsightsScreen() {
  const [tab, setTab] = useState<Tab>("market");
  const [filter, apply] = useState(empty);
  const personal = tab === "plan" || tab === "report";
  return (
    <section className="screen">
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
          {personal ? (
            <Personal plan={tab === "plan"} />
          ) : (
            <>
              <Filters filter={filter} apply={apply} />
              <Market tab={tab} filter={filter} />
            </>
          )}
        </div>
      </div>
    </section>
  );
}
