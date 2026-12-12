//! A public listing is not automatically licensed for onward processing.
//! The same checks apply to every provider, custom endpoints and retries.
use super::contracts::{
    EmmyComparison, EmmyMessage, EmmyMessageContent, EmmyToolResult, LlmError,
    MAX_CONVERSATION_MESSAGES,
};

// Jobicy permits AI uses; the Swedish JobSearch API publishes its dataset
// under CC0. Unknown / legacy source IDs stay local until reviewed.
const MODEL_SOURCES: [&str; 2] = ["jobicy", "jobtech"];

pub(super) fn allows(source: &str) -> bool {
    MODEL_SOURCES.contains(&source)
}

pub(super) fn require(source: &str) -> Result<(), LlmError> {
    allows(source)
        .then_some(())
        .ok_or(LlmError::SourceRestricted)
}

/// Narrow the query *before* ranking/pagination so blocked jobs do not
/// displace eligible jobs or affect the totals the provider receives.
pub(super) fn restrict_search(sources: &mut Vec<String>) -> Result<(), LlmError> {
    if sources.is_empty() {
        sources.extend(MODEL_SOURCES.map(str::to_owned));
    } else {
        sources.retain(|source| allows(source));
        if sources.is_empty() {
            // An empty SQL source filter means 'all', not 'none'.
            return Err(LlmError::SourceRestricted);
        }
    }
    Ok(())
}

fn allows_comparison(comparison: &EmmyComparison) -> bool {
    comparison
        .rows
        .iter()
        .all(|row| allows(&row.job.summary.source))
}

pub(super) fn allows_result(result: &EmmyToolResult) -> bool {
    match result {
        EmmyToolResult::SearchJobs { items, .. } => items.iter().all(|job| allows(&job.source)),
        EmmyToolResult::GetJob { job } => allows(&job.summary.source),
        EmmyToolResult::CompareJobs { comparison } => allows_comparison(comparison),
        EmmyToolResult::GetMatchBreakdown { source, .. } => source.as_deref().is_some_and(allows),
        EmmyToolResult::SetShortlist { preview } => allows(&preview.job.source),
    }
}

pub(super) fn allows_message(message: &EmmyMessage) -> bool {
    match &message.content {
        EmmyMessageContent::Tool { result, .. } => allows_result(result),
        EmmyMessageContent::Assistant {
            job_cards,
            comparison,
            ..
        } => {
            job_cards.iter().all(|job| allows(&job.source))
                && comparison.as_ref().is_none_or(allows_comparison)
        }
        EmmyMessageContent::User { .. } | EmmyMessageContent::Notice { .. } => true,
    }
}

pub(super) fn allows_history(messages: &[EmmyMessage]) -> bool {
    // Old free-text replies and memory may quote a listing even after the
    // underlying tool record falls outside the prompt window. Do not replay
    // ambiguous or truncated history. The local conversation is untouched.
    messages.len() < MAX_CONVERSATION_MESSAGES && messages.iter().all(allows_message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_scope_is_closed_and_never_clears_a_filter_to_all() {
        let mut unrestricted = vec![];
        restrict_search(&mut unrestricted).unwrap();
        assert_eq!(unrestricted, ["jobicy", "jobtech"]);
        let mut mixed = vec!["himalayas".into(), "jobtech".into(), "unknown".into()];
        restrict_search(&mut mixed).unwrap();
        assert_eq!(mixed, ["jobtech"]);
        for source in [
            "",
            "jobicy-other",
            "remotive",
            "arbeitnow",
            "remoteok",
            "lever",
            "himalayas",
            "ashby",
            "greenhouse",
        ] {
            assert_eq!(require(source), Err(LlmError::SourceRestricted));
            assert_eq!(
                restrict_search(&mut vec![source.to_owned()]),
                Err(LlmError::SourceRestricted)
            );
        }
    }
}
