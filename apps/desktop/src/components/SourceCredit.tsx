import { toast } from "@/app/store/toastStore";
import { formatSourceLabel } from "@/features/feed/searchLabels";
import { jobIdSchema, openOriginalJob } from "@/lib/catalog";
import { t } from "@/lib/i18n";
import { openSupportLink, providerSite } from "@/lib/support";
import { cn } from "@/lib/utils";

const credited = ["himalayas", "remoteok", "remotive", "trudvsem"] as const;

interface SourceCreditProps {
  source?: string | null;
  jobId?: string | null;
  attribution?: string | null;
  className?: string;
  tabIndex?: number;
}

export function SourceCredit({ source, jobId, attribution, className, tabIndex }: SourceCreditProps) {
  const site = providerSite(source);
  const label = site ? formatSourceLabel(site) : attribution?.trim() || (source && formatSourceLabel(source));
  if (!label) return null;
  if (!jobId && !site) return <span className={className}>{label}</span>;

  // No URL crosses the IPC boundary. The desktop resolves the original job
  // by ID, or uses a closed enum of official sites for aggregate views.
  const launch = async () => {
    try {
      if (jobId) await openOriginalJob(jobIdSchema.parse(jobId));
      else if (site) await openSupportLink(site);
    } catch {
      toast(t("openOriginalError"), { tone: "bad" });
    }
  };

  return (
    <button
      className={cn("link-button source-credit", className)}
      type="button"
      title={jobId ? `${t("openOriginal")} · ${label}` : label}
      tabIndex={tabIndex}
      onClick={(event) => {
        event.stopPropagation();
        void launch();
      }}
    >
      {label}
    </button>
  );
}

export function ProviderCredits({ className }: { className?: string }) {
  return (
    <span className={cn("provider-credits", className)}>
      {credited.map((source) => <SourceCredit key={source} source={source} />)}
    </span>
  );
}
