import { Columns3, X } from "lucide-react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { Button } from "@/components/ui/button";
import { t, tf } from "@/lib/i18n";

/** Keep comparison actions reachable from either list without covering the last result. */
export function CompareTray() {
  const compareIds = useAppUiStore((state) => state.compareIds);
  const clearCompare = useAppUiStore((state) => state.clearCompare);
  const setCompareOpen = useAppUiStore((state) => state.setCompareOpen);
  const open = compareIds.length > 0;
  return (
    <div className="compare-tray" role="region" aria-label={t("comparison")} hidden={!open} inert={!open}>
      <Columns3 aria-hidden="true" className="size-4 text-[var(--text-tertiary)]" />
      <span className="tabular" aria-live="polite">
        <span className="compare-count" key={compareIds.length}>
          {tf("compareSelected", { count: compareIds.length })}
        </span>
      </span>
      <span className="faint">{t("compareTrayHint")}</span>
      <span className="ml-auto flex gap-1.5">
        <Button aria-label={t("clear")} title={t("clear")} onClick={clearCompare} size="sm" variant="ghost">
          <X aria-hidden="true" />
          <span>{t("clear")}</span>
        </Button>
        <Button disabled={compareIds.length < 2} onClick={() => setCompareOpen(true)} size="sm" variant="primary">
          {t("compareOpen")}
        </Button>
      </span>
    </div>
  );
}
