import { useAppUiStore } from "@/app/store/appUiStore";
import { ProviderCredits, SourceCredit } from "@/components/SourceCredit";
import { Button } from "@/components/ui/button";
import { formatSnapshotDate } from "@/features/feed/jobPresentation";
import { formatSourceLabel } from "@/features/feed/searchLabels";
import type { MarketOverview, SalaryStats } from "@/lib/career";
import { formatDate, formatNumber as num } from "@/lib/format";
import { getLocaleTag, t, tf } from "@/lib/i18n";
import { providerSite } from "@/lib/support";

export function SourcesAction() {
  const openSettings = useAppUiStore((s) => s.openSettings);
  return <Button size="sm" onClick={() => openSettings("sources")}>{t("syncOpenSources")}</Button>;
}

interface EvidenceProps {
  sample: MarketOverview["evidence"];
  total: number;
  generatedAt: string;
  sources?: string[];
}

/** Where a query supplies its source breakdown, credit only those sources.
 * Personal aggregates without a breakdown retain the official provider links. */
export function ResultSources({ sources }: { sources?: string[] }) {
  if (!sources) return <ProviderCredits />;
  const distinct = [...new Set(sources.map(providerSite).filter((site) => site !== undefined))];
  if (!distinct.length) return null;
  return (
    <span className="provider-credits">
      {distinct.map((source) => <SourceCredit key={source} source={source} />)}
    </span>
  );
}

export function Evidence({ sample, total, generatedAt, sources }: EvidenceProps) {
  // Posting dates are UTC calendar days in the analysis, not local appointment
  // instants. Don't shift a Monday to Sunday in western time zones.
  const date = new Intl.DateTimeFormat(getLocaleTag(), { timeZone: "UTC", dateStyle: "medium" });
  const snapshot = formatSnapshotDate(sample?.snapshotAt ?? null);
  const unverified = !!(sample?.staleJobs || sample?.snapshotJobs);
  return (
    <div className="catalog-evidence">
      <div>
        <p>
          <strong>{tf("marketCatalogScope", { count: num(total) })}</strong>
          <span>{tf("marketGenerated", { date: formatDate(generatedAt) ?? "—" })}</span>
        </p>
        {total > 0 && <ResultSources sources={sources} />}
        {sample && (
          <>
            <p>
              {sample.earliestPostedAt && sample.latestPostedAt ? tf("marketPostRange", {
                start: date.format(new Date(sample.earliestPostedAt)),
                end: date.format(new Date(sample.latestPostedAt)),
                dated: num(sample.datedJobs),
                total: num(total),
              }) : t("marketNoDates")}
            </p>
            {unverified && (
              <p className="evidence-warning">
                {sample.snapshotJobs > 0 && (
                  <span>
                    {snapshot
                      ? tf("marketSnapshot", { count: num(sample.snapshotJobs), date: snapshot })
                      : tf("marketUnverified", { count: num(sample.snapshotJobs) })}
                  </span>
                )}
                {sample.staleJobs > 0 && <span>{tf("marketStale", { count: num(sample.staleJobs) })}</span>}
              </p>
            )}
          </>
        )}
      </div>
      {unverified && <SourcesAction />}
    </div>
  );
}

/** Keep n visible when the five-salary privacy / stability threshold suppresses the median. */
export function SalarySample({ stats, count }: { stats: SalaryStats | null; count?: number }) {
  if (!stats) return count === undefined ? "—" : num(count);
  return (
    <details className="salary-evidence">
      <summary aria-label={t("salarySources") + " · " + num(stats.sampleSize)}>{num(stats.sampleSize)}</summary>
      {stats.sources.map(({ key, count }) => (
        <span key={key}>
          {providerSite(key) ? <SourceCredit source={key} /> : formatSourceLabel(key)} · {num(count)}
        </span>
      ))}
    </details>
  );
}
