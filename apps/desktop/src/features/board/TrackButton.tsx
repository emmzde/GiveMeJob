import { Bookmark, BookmarkCheck, ChevronDown } from "lucide-react";
import { useRef, useState } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { toast } from "@/app/store/toastStore";
import { Button } from "@/components/ui/button";
import { Menu } from "@/components/ui/popover";
import { useApplicationForJob, useTrackJob } from "@/features/board/hooks";
import { stageLabel } from "@/features/board/stages";
import type { JobId } from "@/lib/catalog";
import { t } from "@/lib/i18n";
import { STAGES } from "@/lib/workspace";

export function TrackButton({ jobId, compact = false }: { jobId: JobId; compact?: boolean }) {
  const application = useApplicationForJob(jobId);
  const track = useTrackJob();
  const setScreen = useAppUiStore((state) => state.setScreen);
  const openApplication = useAppUiStore((state) => state.openApplication);
  const [menuOpen, setMenuOpen] = useState(false);
  const anchorRef = useRef<HTMLButtonElement>(null);
  const current = application.data;

  if (!current || current.archived) {
    return (
      <Button
        aria-keyshortcuts="S"
        disabled={application.isPending || track.isPending}
        onClick={() =>
          track.mutate(
            { jobId },
            {
              onSuccess: (created) =>
                toast(t("trackedToast"), {
                  tone: "good",
                  action: {
                    label: t("openBoard"),
                    run: () => {
                      setScreen("board");
                      openApplication(created.id);
                    },
                  },
                }),
            },
          )
        }
        variant="primary"
      >
        <Bookmark aria-hidden="true" />
        {compact ? null : t("trackJob")}
      </Button>
    );
  }

  return (
    <>
      <Button
        aria-expanded={menuOpen}
        aria-haspopup="menu"
        onClick={() => setMenuOpen((open) => !open)}
        ref={anchorRef}
      >
        <BookmarkCheck aria-hidden="true" className="text-[var(--accent-text)]" />
        {stageLabel(current.stage)}
        <ChevronDown aria-hidden="true" />
      </Button>
      <Menu
        anchorRef={anchorRef}
        items={[
          ...STAGES.map((stage) => ({
            id: stage,
            label: stageLabel(stage),
            icon: <span className="stage-dot" data-stage={stage} />,
            meta: stage === current.stage ? "✓" : undefined,
            onSelect: () => track.mutate({ jobId, stage }),
          })),
          "separator" as const,
          {
            id: "open",
            label: t("openOnBoard"),
            onSelect: () => {
              setScreen("board");
              openApplication(current.id);
            },
          },
        ]}
        label={t("applicationStage")}
        onClose={() => setMenuOpen(false)}
        open={menuOpen}
      />
    </>
  );
}
