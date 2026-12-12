import { useQuery } from "@tanstack/react-query";
import { MessagesSquare, CalendarDays, Trophy } from "lucide-react";
import { Metric, Ranking, Trend } from "@/components/ui/charts";
import { SourceCredit } from "@/components/SourceCredit";
import { DataTable } from "@/components/ui/data-table";
import { EmptyState } from "@/components/ui/controls";
import { ResourceState } from "@/components/ui/resource";
import { formatPercent, formatNumber } from "@/lib/format";
import { t, tf } from "@/lib/i18n";
import { workspaceApi, workspaceKeys, STAGES } from "@/lib/workspace";
import { stageLabel } from "./stages";

function rate(n: number | null) {
  return n === null ? "—" : formatPercent(n);
}
export function StatsView() {
  const query = useQuery({ queryKey: workspaceKeys.stats, queryFn: workspaceApi.stats });
  const s = query.data;
  if (!s)
    return (
      <div className="screen-pad">
        <ResourceState queries={[query]} />
      </div>
    );
  if (!s.total) return <EmptyState title={t("boardEmpty")}>{t("boardEmptyHint")}</EmptyState>;
  return (
    <div className="screen-body screen-pad">
      <div className="screen-wide report-stack">
        <div className="catalog-evidence">
          <div>
            <strong>{tf("boardStageCounts", { count: formatNumber(s.total) })}</strong>
            <p>{tf("boardStatsScope", { count: formatNumber(s.applied) })}</p>
          </div>
        </div>
        <div className="metrics">
          <Metric
            icon={<MessagesSquare />}
            label={t("responseRate")}
            value={rate(s.responseRate)}
            detail={s.applied > 0 && (
              formatNumber(s.responded) + " / " + formatNumber(s.applied) + " · " + t("responseTime") +
              " · " +
              (s.medianDaysToResponse === null ? "—" : formatNumber(Math.round(s.medianDaysToResponse * 10) / 10))
            )}
          />
          <Metric
            icon={<CalendarDays />}
            label={t("interviewRate")}
            value={rate(s.interviewRate)}
            detail={s.applied > 0 && formatNumber(s.reachedInterview) + " / " + formatNumber(s.applied) + " · " + t("upcoming") + " · " + s.interviewsUpcoming}
          />
          <Metric
            icon={<Trophy />}
            label={t("offerRate")}
            value={rate(s.offerRate)}
            detail={s.applied > 0 && formatNumber(s.offers) + " / " + formatNumber(s.applied)}
          />
        </div>
        {s.responseTimeSample !== undefined && (
          <p className="evidence-note">{tf("boardStatsTime", { count: formatNumber(s.responseTimeSample) })}</p>
        )}
        <Trend label={t("weeklyApplications")} data={s.weekly.map((w) => ({
          weekStart: w.weekStart.slice(0, 10) + "T00:00:00",
          count: w.applied,
        }))} />
        <div className="report-grid">
          <Ranking
            label={t("funnel")}
            items={[
              { key: t("stageApplied"), count: s.applied },
              { key: t("replies"), count: s.responded },
              { key: t("interviews"), count: s.reachedInterview },
              { key: t("offers"), count: s.offers },
              { key: t("stageRejected"), count: s.rejected },
            ]}
          />
          <Ranking
            label={t("boardColumns")}
            items={STAGES.map((v) => ({ key: stageLabel(v), count: s.byStage[v] ?? 0 }))}
          />
        </div>
        <section className="panel report-card">
          <h3>{t("bySource")}</h3>
          <DataTable
            rows={s.bySource}
            label={t("bySource")}
            rowKey={(r) => r.source}
            columns={[
              {
                label: t("source"),
                value: (r) => r.source === "Manual" ? t("boardManual") : r.source,
                render: (r) => r.source === "Manual" ? t("boardManual") : <SourceCredit source={r.source} />,
              },
              { label: t("navBoard"), value: (r) => r.applied, numeric: true },
              { label: t("replies"), value: (r) => r.responded, numeric: true },
              {
                label: t("responseRate"),
                numeric: true,
                value: (r) => (r.applied ? r.responded / r.applied : null),
                render: (r) => rate(r.applied ? r.responded / r.applied : null),
              },
            ]}
          />
        </section>
      </div>
    </div>
  );
}
