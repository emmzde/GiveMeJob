import type { JobDetail, JobSummary } from "@/lib/catalog";
import { daysSince } from "@/lib/format";
import { t } from "@/lib/i18n";
export function isExpiredListing(job: Pick<JobDetail, "lifecycle" | "status">, at = Date.now()): boolean {
  if (job.status === "closed" || job.lifecycle?.status === "closed") return true;
  const expiresAt = job.lifecycle?.expiresAt;
  return !!expiresAt && Date.parse(expiresAt) <= at;
}

export function freshnessDot(job: Pick<JobSummary, "status" | "postedAt">): { tone: string; label: string } {
  if (job.status === "closed") return { tone: "dot-bad", label: t("statusClosed") };
  if (job.status === "stale") return { tone: "dot-warn", label: t("statusStale") };
  const age = daysSince(job.postedAt);
  if (job.status === "active" && age !== null && age >= 0 && age <= 14) return { tone: "dot-good", label: t("statusFresh") };
  return { tone: "", label: job.status === "active" ? t("statusActive") : t("statusUnknown") };
}
