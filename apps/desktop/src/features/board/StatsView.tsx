import { useQuery } from "@tanstack/react-query";
import { MessagesSquare, CalendarDays, Trophy } from "lucide-react";
import { Metric, Ranking, Trend } from "@/components/ui/charts";
import { EmptyState } from "@/components/ui/controls";
import { ResourceState } from "@/components/ui/resource";
import { formatPercent, formatNumber } from "@/lib/format";
import { t } from "@/lib/i18n";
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
        <div className="metrics">
          <Metric
            icon={<MessagesSquare />}
            label={t("responseRate")}
            value={rate(s.responseRate)}
            detail={
              t("responseTime") +
              " · " +
              (s.medianDaysToResponse === null ? "—" : formatNumber(Math.round(s.medianDaysToResponse * 10) / 10))
            }
          />
          <Metric
            icon={<CalendarDays />}
            label={t("interviewRate")}
            value={rate(s.interviewRate)}
            detail={t("upcoming") + " · " + s.interviewsUpcoming}
          />
          <Metric
            icon={<Trophy />}
            label={t("offerRate")}
            value={rate(s.offerRate)}
            detail={t("offers") + " · " + s.offers}
          />
        </div>
        <Trend label={t("weeklyApplications")} data={s.weekly.map((w) => ({ ...w, count: w.applied }))} />
        <div className="report-grid">
          <Ranking
            label={t("funnel")}
            items={[
              { key: t("stageApplied"), count: s.applied },
              { key: t("replies"), count: s.responded },
              { key: t("interviews"), count: s.reachedInterview },
              { key: t("offers"), count: s.offers },
            ]}
          />
          <Ranking
            label={t("boardColumns")}
            items={STAGES.map((v) => ({ key: stageLabel(v), count: s.byStage[v] ?? 0 }))}
          />
        </div>
        <section className="panel report-card">
          <h3>{t("bySource")}</h3>
          <table className="table">
            <thead>
              <tr>
                <th>{t("source")}</th>
                <th>{t("navBoard")}</th>
                <th>{t("replies")}</th>
                <th>{t("responseRate")}</th>
              </tr>
            </thead>
            <tbody>
              {s.bySource.map((r) => (
                <tr key={r.source}>
                  <td>{r.source}</td>
                  <td>{r.applied}</td>
                  <td>{r.responded}</td>
                  <td>{rate(r.applied ? r.responded / r.applied : null)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      </div>
    </div>
  );
}
