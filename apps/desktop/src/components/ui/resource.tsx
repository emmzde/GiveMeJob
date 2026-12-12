import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/controls";
import { t } from "@/lib/i18n";

type Resource = { isError: boolean; isPending: boolean; refetch(): Promise<unknown> };
export function ResourceState({ queries }: { queries: Resource[] }) {
  const errors = queries.filter((q) => q.isError);
  if (errors.length)
    return (
      <div role="alert" className="callout callout-bad items-center">
        {t("loadFailed")}{" "}
        <Button size="sm" onClick={() => errors.forEach((q) => void q.refetch())}>
          {t("retry")}
        </Button>
      </div>
    );
  if (!queries.some((q) => q.isPending)) return null;
  return (
    <div role="status" className="grid gap-3 py-4" aria-label={t("loading")}>
      <Skeleton className="h-6 w-1/3" />
      <Skeleton className="h-14" />
      <Skeleton className="h-14" />
    </div>
  );
}
