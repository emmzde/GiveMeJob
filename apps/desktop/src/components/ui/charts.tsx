import { useId, useState, type ReactNode } from "react";
import { formatCompact, formatDate, formatNumber, formatShortDate } from "@/lib/format";
import { t } from "@/lib/i18n";

export function Metric({
  label,
  value,
  icon,
  detail,
}: {
  label: string;
  value: ReactNode;
  icon: ReactNode;
  detail?: ReactNode;
}) {
  return (
    <article className="panel metric">
      <div className="flex items-center gap-2 muted">
        {icon}
        {label}
      </div>
      <div className="metric-number">{value}</div>
      {detail && <div className="faint">{detail}</div>}
    </article>
  );
}

export function Ranking({
  label,
  items,
  select,
}: {
  label: string;
  items: readonly { key: string; count: number }[];
  select?: (key: string) => void;
}) {
  const max = Math.max(1, ...items.map((x) => x.count));
  return (
    <section className="panel report-card">
      <h3>{label}</h3>
      <div className="bars">
        {!items.length && <p className="muted">{t("unknown")}</p>}
        {items.map(({ key, count }) => (
          <div className="bar-row" key={key}>
            {select ? (
              <button className="bar-label" title={key} onClick={() => select(key)}>
                {key}
              </button>
            ) : (
              <span className="bar-label" title={key}>
                {key || t("unknown")}
              </span>
            )}
            <span className="bar-track">
              {count > 0 && <span className="bar-fill" style={{ width: (count / max) * 100 + "%" }} />}
            </span>
            <span className="bar-value">{formatNumber(count)}</span>
          </div>
        ))}
      </div>
    </section>
  );
}

export function Trend({ label, data }: { label: string; data: readonly { weekStart: string; count: number }[] }) {
  const uid = useId();
  const [index, setIndex] = useState<number | null>(null);
  const [range, setRange] = useState(12);
  const points = data.slice(-range);
  const total = points.reduce((sum, d) => sum + d.count, 0);
  const max = Math.max(1, ...points.map((x) => x.count));
  const unit = 10 ** Math.floor(Math.log10(max / 4));
  const step = Math.max(1, Math.ceil(max / 4 / unit) * unit);
  const x = (i: number) => (i / Math.max(1, points.length - 1)) * 100;
  const y = (n: number) => 100 - (n / (4 * step)) * 100;
  const line = points.map((d, i) => (i === 0 ? "M" : "L") + x(i) + " " + y(d.count)).join(" ");
  const active = index === null ? null : points[index];
  return (
    <section className="panel report-card">
      <div className="flex items-start justify-between">
        <div>
          <h3>{label}</h3>
          <strong className="metric-number">{formatNumber(total)}</strong>
        </div>
        <select
          className="select"
          aria-label={t("period")}
          value={range}
          onChange={(e) => {
            setRange(Number(e.target.value));
            setIndex(null);
          }}
        >
          {[12, 8, 4].map((n) => (
            <option value={n} key={n}>
              {n} {t("weeks")}
            </option>
          ))}
        </select>
      </div>
      <div
        className="chart-area"
        onMouseLeave={() => setIndex(null)}
        onMouseMove={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          setIndex(Math.round(Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)) * (points.length - 1)));
        }}
      >
        {[0, 1, 2, 3, 4].map((n) => (
          <div key={n} className="chart-line" style={{ bottom: n * 25 + "%" }}>
            <span>{formatCompact(step * n)}</span>
          </div>
        ))}
        <svg width="100%" height="100%" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden>
          <defs>
            <linearGradient id={uid} x1="0" x2="0" y1="0" y2="1">
              <stop stopColor="currentColor" stopOpacity=".32" />
              <stop offset="1" stopColor="currentColor" stopOpacity=".01" />
            </linearGradient>
          </defs>
          {!!line && (
            <>
              <path d={line + " L100 100 L0 100 Z"} fill={"url(#" + uid + ")"} />
              <path
                d={line}
                stroke="currentColor"
                strokeWidth="1.8"
                fill="none"
                vectorEffect="non-scaling-stroke"
                strokeLinejoin="round"
              />
            </>
          )}
        </svg>
        {points.map((p, i) => (
          <button
            type="button"
            key={p.weekStart}
            className="chart-tick"
            style={{ left: x(i) + "%" }}
            aria-label={formatDate(p.weekStart) + ", " + formatNumber(p.count)}
            onFocus={() => setIndex(i)}
            onClick={() => setIndex(i)}
            onBlur={() => setIndex(null)}
          >
            <span>{formatShortDate(p.weekStart)}</span>
          </button>
        ))}
        {active && index !== null && (
          <div className="chart-cross" style={{ left: x(index) + "%" }}>
            <i style={{ top: y(active.count) + "%" }} />
            <div className="chart-tooltip" data-flip={x(index) > 65}>
              <span className="muted">{formatDate(active.weekStart)}</span>
              <strong>{formatNumber(active.count)}</strong>
            </div>
          </div>
        )}
      </div>
    </section>
  );
}
