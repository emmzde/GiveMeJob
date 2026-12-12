import type { EmmyMessage } from "@/lib/emmy";
import { getActiveLocale } from "@/lib/i18n";

// UI hints only. The Rust source policy enforces this at every transport boundary.
export function canUseJobForAI(source: string | undefined): boolean {
  return source === "jobicy" || source === "jobtech";
}

export function localListingNotice(): string {
  return getActiveLocale() === "ru"
    ? "Эта вакансия доступна только на устройстве. Для работы с ИИ выберите вакансию Jobicy или JobSearch."
    : "This listing stays on your device. Choose a Jobicy or JobSearch listing for AI tools.";
}

export function canReplayConversation(messages: readonly EmmyMessage[]): boolean {
  if (messages.length >= 500) return false;
  return messages.every(({ content }) => {
    if (content.type === "assistant") {
      return content.jobCards.every((job) => canUseJobForAI(job.source))
        && (!content.comparison || content.comparison.rows.every(({ job }) => canUseJobForAI(job.summary.source)));
    }
    if (content.type !== "tool") return true;
    const result = content.result;
    switch (result.type) {
      case "search_jobs":
        return result.items.every((job) => canUseJobForAI(job.source));
      case "get_job":
        return canUseJobForAI(result.job.summary.source);
      case "compare_jobs":
        return result.comparison.rows.every(({ job }) => canUseJobForAI(job.summary.source));
      case "get_match_breakdown":
        return canUseJobForAI(result.source);
      case "set_shortlist":
        return canUseJobForAI(result.preview.job.source);
    }
  });
}
