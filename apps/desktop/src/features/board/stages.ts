import { t } from "@/lib/i18n";
import type { MessageKey } from "@/lib/i18n";
import type { Stage } from "@/lib/workspace";

const stageKeys: Readonly<Record<Stage, MessageKey>> = {
  saved: "stageSaved",
  applied: "stageApplied",
  interview: "stageInterview",
  offer: "stageOffer",
  rejected: "stageRejected",
};

export function stageLabel(stage: Stage): string {
  return t(stageKeys[stage]);
}
