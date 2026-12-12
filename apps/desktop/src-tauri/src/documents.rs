//! Imported resumes and Emmy Studio documents stored in `user.sqlite`.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    ipc::IpcError,
    resume::{ParsedResume, ResumeFormat, StoredResume},
    timeutil::now_rfc3339,
    workspace::new_id,
};

/// Older imports beyond this count are removed; the primary resume is always kept.
const MAX_RESUMES: usize = 10;
const MAX_DOCUMENTS_PER_KIND: usize = 200;
const MAX_DOCUMENT_BYTES: usize = 512 * 1024;

fn db(_: rusqlite::Error) -> IpcError {
    IpcError::UserDataUnavailable
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResumeSummary {
    pub(crate) id: String,
    pub(crate) file_name: String,
    pub(crate) format: ResumeFormat,
    pub(crate) imported_at: String,
    pub(crate) is_primary: bool,
    pub(crate) skill_count: u32,
    pub(crate) word_count: u32,
}

fn format_from_str(value: &str) -> ResumeFormat {
    match value {
        "pdf" => ResumeFormat::Pdf,
        "docx" => ResumeFormat::Docx,
        _ => ResumeFormat::Txt,
    }
}

fn clean_file_name(value: &str) -> String {
    let name = value
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(value)
        .chars()
        .filter(|character| !character.is_control())
        .take(160)
        .collect::<String>();
    if name.trim().is_empty() {
        "resume".to_owned()
    } else {
        name.trim().to_owned()
    }
}

/// Stores an import and makes it the primary resume.
pub(crate) fn save_resume(
    connection: &Connection,
    file_name: &str,
    format: ResumeFormat,
    text: &str,
    parsed: &ParsedResume,
) -> Result<StoredResume, IpcError> {
    let id = new_id(connection)?;
    let imported_at = now_rfc3339();
    let parsed_json = serde_json::to_string(parsed).map_err(|_| IpcError::Internal)?;
    let file_name = clean_file_name(file_name);
    let transaction = connection.unchecked_transaction().map_err(db)?;
    transaction
        .execute("UPDATE resumes SET is_primary = 0", [])
        .map_err(db)?;
    transaction
        .execute(
            "INSERT INTO resumes(id, file_name, format, imported_at, text, parsed_json, is_primary)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)",
            params![
                id,
                file_name,
                format.as_str(),
                imported_at,
                text,
                parsed_json
            ],
        )
        .map_err(db)?;
    transaction
        .execute(
            "DELETE FROM resumes WHERE is_primary = 0 AND id NOT IN (
               SELECT id FROM resumes WHERE is_primary = 0
               ORDER BY imported_at DESC, rowid DESC LIMIT ?1)",
            // The new primary has its own slot. Timestamps have second
            // precision, so use insertion order to break ties during a burst.
            [i64::try_from(MAX_RESUMES - 1).unwrap_or(9)],
        )
        .map_err(db)?;
    transaction.commit().map_err(db)?;
    Ok(StoredResume {
        id,
        file_name,
        format,
        imported_at,
        parsed: parsed.clone(),
        text: text.to_owned(),
    })
}

fn read_resume(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<(String, String, String, String, String, String)> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
    ))
}

fn to_stored(
    raw: (String, String, String, String, String, String),
) -> Result<StoredResume, IpcError> {
    let (id, file_name, format, imported_at, text, parsed_json) = raw;
    let parsed = serde_json::from_str(&parsed_json).map_err(|_| IpcError::UserDataUnavailable)?;
    Ok(StoredResume {
        id,
        file_name,
        format: format_from_str(&format),
        imported_at,
        parsed,
        text,
    })
}

pub(crate) fn primary_resume(connection: &Connection) -> Result<Option<StoredResume>, IpcError> {
    connection
        .query_row(
            "SELECT id, file_name, format, imported_at, text, parsed_json FROM resumes
             ORDER BY is_primary DESC, imported_at DESC, rowid DESC LIMIT 1",
            [],
            read_resume,
        )
        .optional()
        .map_err(db)?
        .map(to_stored)
        .transpose()
}

pub(crate) fn list_resumes(connection: &Connection) -> Result<Vec<ResumeSummary>, IpcError> {
    let mut statement = connection
        .prepare(
            "SELECT id, file_name, format, imported_at, is_primary,
                    json_array_length(parsed_json, '$.skills'), coalesce(json_extract(parsed_json, '$.wordCount'), 0)
             FROM resumes ORDER BY is_primary DESC, imported_at DESC, rowid DESC",
        )
        .map_err(db)?;
    let rows = statement
        .query_map([], |row| {
            Ok(ResumeSummary {
                id: row.get(0)?,
                file_name: row.get(1)?,
                format: format_from_str(&row.get::<_, String>(2)?),
                imported_at: row.get(3)?,
                is_primary: row.get::<_, i64>(4)? == 1,
                skill_count: u32::try_from(row.get::<_, i64>(5)?).unwrap_or(0),
                word_count: u32::try_from(row.get::<_, i64>(6)?).unwrap_or(0),
            })
        })
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    Ok(rows)
}

pub(crate) fn set_primary_resume(connection: &Connection, id: &str) -> Result<(), IpcError> {
    let transaction = connection.unchecked_transaction().map_err(db)?;
    let exists = transaction
        .query_row("SELECT 1 FROM resumes WHERE id = ?1", [id], |_| Ok(()))
        .optional()
        .map_err(db)?
        .is_some();
    if !exists {
        return Err(IpcError::NotFound);
    }
    transaction
        .execute(
            "UPDATE resumes SET is_primary = CASE WHEN id = ?1 THEN 1 ELSE 0 END",
            [id],
        )
        .map_err(db)?;
    transaction.commit().map_err(db)
}

pub(crate) fn delete_resume(connection: &Connection, id: &str) -> Result<(), IpcError> {
    let transaction = connection.unchecked_transaction().map_err(db)?;
    let removed = transaction
        .execute("DELETE FROM resumes WHERE id = ?1", [id])
        .map_err(db)?;
    if removed == 0 {
        return Err(IpcError::NotFound);
    }
    // Keep exactly one primary resume when any remain.
    transaction
        .execute(
            "UPDATE resumes SET is_primary = 1 WHERE id = (SELECT id FROM resumes ORDER BY imported_at DESC, rowid DESC LIMIT 1)
               AND NOT EXISTS (SELECT 1 FROM resumes WHERE is_primary = 1)",
            [],
        )
        .map_err(db)?;
    transaction.commit().map_err(db)
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DocumentKind {
    ResumeReview,
    TailoredResume,
    CoverLetter,
    InterviewSession,
    CareerOutlook,
    LearningPlan,
}

impl DocumentKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::ResumeReview => "resume_review",
            Self::TailoredResume => "tailored_resume",
            Self::CoverLetter => "cover_letter",
            Self::InterviewSession => "interview_session",
            Self::CareerOutlook => "career_outlook",
            Self::LearningPlan => "learning_plan",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "resume_review" => Self::ResumeReview,
            "tailored_resume" => Self::TailoredResume,
            "cover_letter" => Self::CoverLetter,
            "interview_session" => Self::InterviewSession,
            "career_outlook" => Self::CareerOutlook,
            "learning_plan" => Self::LearningPlan,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DocumentSummary {
    pub(crate) id: String,
    pub(crate) kind: DocumentKind,
    pub(crate) job_id: Option<String>,
    pub(crate) title: String,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmmyDocument {
    #[serde(flatten)]
    pub(crate) summary: DocumentSummary,
    pub(crate) content: Value,
}

fn clean_title(title: &str) -> String {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut characters = title.chars();
    let short = characters.by_ref().take(160).collect::<String>();
    if short.is_empty() {
        "Untitled".to_owned()
    } else if characters.next().is_some() {
        format!("{short}…")
    } else {
        short
    }
}

pub(crate) fn save_document(
    connection: &Connection,
    kind: DocumentKind,
    job_id: Option<i64>,
    title: &str,
    content: &Value,
) -> Result<DocumentSummary, IpcError> {
    let content_json = serde_json::to_string(content).map_err(|_| IpcError::Internal)?;
    if content_json.len() > MAX_DOCUMENT_BYTES {
        return Err(IpcError::InvalidQuery);
    }
    let id = new_id(connection)?;
    let now = now_rfc3339();
    let title = clean_title(title);
    connection
        .execute(
            "INSERT INTO emmy_documents(id, kind, job_id, title, content_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![id, kind.as_str(), job_id, title, content_json, now],
        )
        .map_err(db)?;
    connection
        .execute(
            "DELETE FROM emmy_documents WHERE kind = ?1 AND id NOT IN (
               SELECT id FROM emmy_documents WHERE kind = ?1 ORDER BY updated_at DESC LIMIT ?2)",
            params![
                kind.as_str(),
                i64::try_from(MAX_DOCUMENTS_PER_KIND).unwrap_or(200)
            ],
        )
        .map_err(db)?;
    Ok(DocumentSummary {
        id,
        kind,
        job_id: job_id.map(|id| id.to_string()),
        title,
        created_at: now.clone(),
        updated_at: now,
    })
}

pub(crate) fn update_document_content(
    connection: &Connection,
    id: &str,
    content: &Value,
) -> Result<(), IpcError> {
    let content_json = serde_json::to_string(content).map_err(|_| IpcError::Internal)?;
    if content_json.len() > MAX_DOCUMENT_BYTES {
        return Err(IpcError::InvalidQuery);
    }
    let changed = connection
        .execute(
            "UPDATE emmy_documents SET content_json = ?1, updated_at = ?2 WHERE id = ?3",
            params![content_json, now_rfc3339(), id],
        )
        .map_err(db)?;
    if changed == 0 {
        return Err(IpcError::NotFound);
    }
    Ok(())
}

fn read_summary(row: &rusqlite::Row<'_>) -> rusqlite::Result<DocumentSummary> {
    let kind: String = row.get(1)?;
    Ok(DocumentSummary {
        id: row.get(0)?,
        kind: DocumentKind::parse(&kind).unwrap_or(DocumentKind::ResumeReview),
        job_id: row.get::<_, Option<i64>>(2)?.map(|id| id.to_string()),
        title: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

pub(crate) fn list_documents(
    connection: &Connection,
    kind: Option<DocumentKind>,
) -> Result<Vec<DocumentSummary>, IpcError> {
    let mut statement = connection
        .prepare(
            "SELECT id, kind, job_id, title, created_at, updated_at FROM emmy_documents
             WHERE ?1 IS NULL OR kind = ?1 ORDER BY updated_at DESC LIMIT 300",
        )
        .map_err(db)?;
    let rows = statement
        .query_map([kind.map(DocumentKind::as_str)], read_summary)
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    Ok(rows)
}

pub(crate) fn get_document(connection: &Connection, id: &str) -> Result<EmmyDocument, IpcError> {
    let (summary, content_json) = connection
        .query_row(
            "SELECT id, kind, job_id, title, created_at, updated_at, content_json FROM emmy_documents WHERE id = ?1",
            [id],
            |row| Ok((read_summary(row)?, row.get::<_, String>(6)?)),
        )
        .optional()
        .map_err(db)?
        .ok_or(IpcError::NotFound)?;
    let content = serde_json::from_str(&content_json).map_err(|_| IpcError::UserDataUnavailable)?;
    Ok(EmmyDocument { summary, content })
}

pub(crate) fn delete_document(connection: &Connection, id: &str) -> Result<(), IpcError> {
    connection
        .execute("DELETE FROM emmy_documents WHERE id = ?1", [id])
        .map_err(db)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{resume::parse_resume, user::UserStore};

    #[test]
    fn rapid_imports_keep_exactly_ten_and_promote_the_latest_remaining_resume() {
        let directory = tempfile::tempdir().expect("temp");
        let store = UserStore::for_test(directory.path().join("user.sqlite"));
        let connection = store.connection().expect("connection");
        let text = "Candidate\nBackend Engineer\nSkills: Rust, SQL, Python";
        let parsed = parse_resume(text);
        for index in 0..12 {
            save_resume(
                &connection,
                &format!("{index}.txt"),
                ResumeFormat::Txt,
                text,
                &parsed,
            )
            .expect("store");
            connection
                .execute(
                    "UPDATE resumes SET imported_at = '2020-01-01T00:00:00Z'",
                    [],
                )
                .expect("same timestamp");
        }
        let rows = list_resumes(&connection).expect("list");
        assert_eq!(rows.len(), MAX_RESUMES);
        assert_eq!(rows[0].file_name, "11.txt");
        assert_eq!(rows.last().expect("oldest").file_name, "2.txt");
        delete_resume(&connection, &rows[0].id).expect("remove primary");
        let remaining = list_resumes(&connection).expect("remaining");
        assert_eq!(remaining[0].file_name, "10.txt");
        assert_eq!(remaining.iter().filter(|item| item.is_primary).count(), 1);
    }

    #[test]
    fn resumes_keep_one_primary_and_documents_round_trip() {
        let directory = tempfile::tempdir().expect("temp");
        let store = UserStore::for_test(directory.path().join("user.sqlite"));
        let connection = store.connection().expect("connection");
        let text = "Jane Doe\nSenior Data Engineer\nSkills: Python, SQL, Apache Spark\n";
        let parsed = parse_resume(text);
        let first = save_resume(
            &connection,
            "C:\\Users\\x\\cv-old.pdf",
            ResumeFormat::Pdf,
            text,
            &parsed,
        )
        .expect("first");
        assert_eq!(first.file_name, "cv-old.pdf");
        let second =
            save_resume(&connection, "cv.docx", ResumeFormat::Docx, text, &parsed).expect("second");
        assert_eq!(
            primary_resume(&connection)
                .expect("primary")
                .expect("some")
                .id,
            second.id
        );
        let listed = list_resumes(&connection).expect("list");
        assert_eq!(listed.len(), 2);
        assert!(listed[0].is_primary && listed[0].skill_count >= 3);
        set_primary_resume(&connection, &first.id).expect("primary");
        assert_eq!(
            primary_resume(&connection)
                .expect("primary")
                .expect("some")
                .id,
            first.id
        );
        delete_resume(&connection, &first.id).expect("delete");
        let remaining = list_resumes(&connection).expect("list");
        assert_eq!(remaining.len(), 1);
        assert!(
            remaining[0].is_primary,
            "a remaining resume becomes primary"
        );
        assert_eq!(
            primary_resume(&connection)
                .expect("primary")
                .expect("some")
                .parsed,
            parsed
        );

        let saved = save_document(
            &connection,
            DocumentKind::CoverLetter,
            Some(42),
            "Letter — ACME",
            &json!({"body": "Hi"}),
        )
        .expect("save");
        update_document_content(&connection, &saved.id, &json!({"body": "Hello"})).expect("update");
        let loaded = get_document(&connection, &saved.id).expect("get");
        assert_eq!(loaded.content["body"], "Hello");
        assert_eq!(loaded.summary.job_id.as_deref(), Some("42"));
        assert_eq!(
            list_documents(&connection, Some(DocumentKind::CoverLetter))
                .expect("list")
                .len(),
            1
        );
        assert!(
            list_documents(&connection, Some(DocumentKind::ResumeReview))
                .expect("list")
                .is_empty()
        );
        delete_document(&connection, &saved.id).expect("delete");
        assert_eq!(
            get_document(&connection, &saved.id),
            Err(IpcError::NotFound)
        );
    }
}
