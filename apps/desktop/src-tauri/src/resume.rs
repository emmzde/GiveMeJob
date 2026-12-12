//! Resume import: text extraction from PDF, DOCX and plain text, followed by a
//! deterministic parser for skills, work experience, education and languages.
//! Everything runs locally; nothing is sent to a network service. The parser is
//! best-effort and returns warnings so the UI can ask the user to review the
//! extracted data before it changes the profile.

use std::{
    collections::BTreeSet,
    io::{Cursor, Read},
    path::Path,
    sync::OnceLock,
};

use quick_xml::{events::Event, Reader};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::{
    ipc::IpcError,
    library::ingest::infer_seniority,
    search::dto::Seniority,
    skills::{taxonomy, SkillCategory},
    textutil::tidy_text,
    timeutil::{now_unix, unix_to_rfc3339},
};

pub(crate) const MAX_RESUME_BYTES: u64 = 15 * 1024 * 1024;
const MAX_DOCX_XML_BYTES: u64 = 25 * 1024 * 1024;
const MAX_RESUME_TEXT_CHARS: usize = 60_000;

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ResumeFormat {
    Pdf,
    Docx,
    Txt,
}

impl ResumeFormat {
    pub(crate) fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "pdf" => Some(Self::Pdf),
            "docx" => Some(Self::Docx),
            "txt" | "md" => Some(Self::Txt),
            _ => None,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Docx => "docx",
            Self::Txt => "txt",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EducationLevel {
    Secondary,
    Associate,
    Bachelor,
    Master,
    Doctorate,
    Certificate,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResumeSkill {
    pub(crate) name: String,
    pub(crate) category: SkillCategory,
    pub(crate) mentions: u32,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExperienceEntry {
    pub(crate) title: Option<String>,
    pub(crate) company: Option<String>,
    /// `YYYY-MM`
    pub(crate) start: String,
    /// `YYYY-MM`, absent for current roles.
    pub(crate) end: Option<String>,
    pub(crate) current: bool,
    pub(crate) months: u32,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EducationEntry {
    pub(crate) level: Option<EducationLevel>,
    pub(crate) degree: Option<String>,
    pub(crate) institution: Option<String>,
    pub(crate) year: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ParsedResume {
    pub(crate) headline: Option<String>,
    pub(crate) skills: Vec<ResumeSkill>,
    pub(crate) experience: Vec<ExperienceEntry>,
    pub(crate) education: Vec<EducationEntry>,
    pub(crate) languages: Vec<String>,
    pub(crate) total_experience_years: Option<f64>,
    pub(crate) seniority: Option<Seniority>,
    pub(crate) roles: Vec<String>,
    pub(crate) sections: Vec<String>,
    pub(crate) warnings: Vec<String>,
    pub(crate) word_count: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoredResume {
    pub(crate) id: String,
    pub(crate) file_name: String,
    pub(crate) format: ResumeFormat,
    pub(crate) imported_at: String,
    pub(crate) parsed: ParsedResume,
    pub(crate) text: String,
}

/// Reads and extracts text from a resume file chosen by the user.
pub(crate) fn extract_text(path: &Path) -> Result<(ResumeFormat, String), IpcError> {
    let format = ResumeFormat::from_path(path).ok_or(IpcError::InvalidQuery)?;
    let file = std::fs::File::open(path).map_err(|_| IpcError::NotFound)?;
    let metadata = file.metadata().map_err(|_| IpcError::NotFound)?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_RESUME_BYTES {
        return Err(IpcError::InvalidQuery);
    }
    let mut bytes = Vec::new();
    file.take(MAX_RESUME_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| IpcError::InvalidQuery)?;
    let text = extract_text_from_bytes(format, &bytes)?;
    Ok((format, text))
}

pub(crate) fn extract_text_from_bytes(
    format: ResumeFormat,
    bytes: &[u8],
) -> Result<String, IpcError> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_RESUME_BYTES {
        return Err(IpcError::InvalidQuery);
    }
    let raw = match format {
        ResumeFormat::Txt => plain_text(bytes)?,
        ResumeFormat::Docx => docx_text(bytes)?,
        ResumeFormat::Pdf => {
            // pdf-extract can panic on malformed files; treat that as unreadable input.
            std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes))
                .map_err(|_| IpcError::InvalidQuery)?
                .map_err(|_| IpcError::InvalidQuery)?
        }
    };
    let cleaned = clean_extracted(&raw);
    if cleaned.is_empty() {
        return Err(IpcError::InvalidQuery);
    }
    Ok(cleaned.chars().take(MAX_RESUME_TEXT_CHARS).collect())
}

fn plain_text(bytes: &[u8]) -> Result<String, IpcError> {
    // Windows text editors can export UTF-16. Never silently convert a
    // mislabeled binary file into a résumé full of replacement characters.
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let little = bytes[0] == 0xff;
        let units = bytes[2..].chunks_exact(2);
        if !units.remainder().is_empty() {
            return Err(IpcError::InvalidQuery);
        }
        let units = units
            .map(|pair| {
                let unit = [pair[0], pair[1]];
                if little {
                    u16::from_le_bytes(unit)
                } else {
                    u16::from_be_bytes(unit)
                }
            })
            .collect::<Vec<_>>();
        return String::from_utf16(&units).map_err(|_| IpcError::InvalidQuery);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| IpcError::InvalidQuery)?;
    if text.contains('\0') {
        return Err(IpcError::InvalidQuery);
    }
    Ok(text.trim_start_matches('\u{feff}').to_owned())
}

fn clean_extracted(raw: &str) -> String {
    let normalized = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\u{0}', "")
        .replace(['\u{2022}', '\u{25cf}', '\u{25aa}', '\u{f0b7}'], "•")
        .replace('\u{00ad}', "");
    tidy_text(&normalized)
}

fn docx_text(bytes: &[u8]) -> Result<String, IpcError> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| IpcError::InvalidQuery)?;
    let mut document = archive
        .by_name("word/document.xml")
        .map_err(|_| IpcError::InvalidQuery)?;
    if document.size() > MAX_DOCX_XML_BYTES {
        return Err(IpcError::InvalidQuery);
    }
    let mut xml = String::new();
    document
        .by_ref()
        .take(MAX_DOCX_XML_BYTES + 1)
        .read_to_string(&mut xml)
        .map_err(|_| IpcError::InvalidQuery)?;
    if xml.len() as u64 > MAX_DOCX_XML_BYTES {
        return Err(IpcError::InvalidQuery);
    }
    let mut reader = Reader::from_str(&xml);
    let mut output = String::with_capacity(xml.len() / 4);
    let mut in_text = false;
    let mut complete_document = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => match element.local_name().as_ref() {
                b"t" => in_text = true,
                b"tab" => output.push('\t'),
                b"br" | b"cr" => output.push('\n'),
                _ => {}
            },
            Ok(Event::Empty(element)) => match element.local_name().as_ref() {
                b"tab" => output.push('\t'),
                b"br" | b"cr" => output.push('\n'),
                _ => {}
            },
            Ok(Event::End(element)) => match element.local_name().as_ref() {
                b"document" => complete_document = true,
                b"t" => in_text = false,
                b"p" => output.push('\n'),
                b"tc" => output.push('\t'),
                _ => {}
            },
            Ok(Event::Text(text)) if in_text => {
                output.push_str(&text.unescape().map_err(|_| IpcError::InvalidQuery)?);
            }
            Ok(Event::CData(text)) if in_text => {
                output.push_str(
                    std::str::from_utf8(text.as_ref()).map_err(|_| IpcError::InvalidQuery)?,
                );
            }
            Ok(Event::Eof) if complete_document && !in_text => break,
            Ok(Event::Eof) => return Err(IpcError::InvalidQuery),
            Ok(_) => {}
            Err(_) => return Err(IpcError::InvalidQuery),
        }
    }
    Ok(output)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Header,
    Summary,
    Experience,
    Education,
    Skills,
    Languages,
    Projects,
    Certifications,
    Other,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Self::Header => "header",
            Self::Summary => "summary",
            Self::Experience => "experience",
            Self::Education => "education",
            Self::Skills => "skills",
            Self::Languages => "languages",
            Self::Projects => "projects",
            Self::Certifications => "certifications",
            Self::Other => "other",
        }
    }
}

fn heading(line: &str) -> Option<Section> {
    // Accept section headings from both Markdown and text-layer PDF exports.
    let trimmed = line
        .trim_matches(|ch: char| ch.is_whitespace() || matches!(ch, '#' | '*' | '_' | ':' | '•'));
    if trimmed.is_empty() || trimmed.chars().count() > 40 {
        return None;
    }
    let key = trimmed.to_lowercase();
    let matches = |options: &[&str]| options.iter().any(|option| key == *option);
    Some(
        if matches(&[
            "experience",
            "work experience",
            "professional experience",
            "employment",
            "employment history",
            "work history",
            "career history",
            "relevant experience",
            "опыт работы",
            "опыт",
            "профессиональный опыт",
            "трудовая деятельность",
            "места работы",
            "berufserfahrung",
        ]) {
            Section::Experience
        } else if matches(&[
            "education",
            "academic background",
            "education and training",
            "образование",
            "обучение",
            "ausbildung",
        ]) {
            Section::Education
        } else if matches(&[
            "skills",
            "technical skills",
            "core skills",
            "key skills",
            "competencies",
            "core competencies",
            "tech stack",
            "technologies",
            "tools",
            "skills & tools",
            "skills and tools",
            "навыки",
            "ключевые навыки",
            "технические навыки",
            "профессиональные навыки",
            "стек",
            "стек технологий",
            "технологии",
            "kenntnisse",
        ]) {
            Section::Skills
        } else if matches(&[
            "summary",
            "profile",
            "professional summary",
            "about",
            "about me",
            "objective",
            "о себе",
            "обо мне",
            "резюме",
            "цель",
            "профиль",
        ]) {
            Section::Summary
        } else if matches(&[
            "languages",
            "language skills",
            "языки",
            "знание языков",
            "иностранные языки",
            "sprachen",
        ]) {
            Section::Languages
        } else if matches(&[
            "projects",
            "personal projects",
            "selected projects",
            "проекты",
            "pet-проекты",
        ]) {
            Section::Projects
        } else if matches(&[
            "certifications",
            "certificates",
            "courses",
            "licenses & certifications",
            "сертификаты",
            "курсы",
            "повышение квалификации",
        ]) {
            Section::Certifications
        } else if matches(&[
            "interests",
            "hobbies",
            "references",
            "awards",
            "publications",
            "volunteering",
            "интересы",
            "хобби",
            "награды",
            "публикации",
        ]) {
            Section::Other
        } else {
            return None;
        },
    )
}

const MONTHS: [(&[&str], u32); 12] = [
    (
        &["jan", "january", "янв", "январь", "января", "jän", "januar"],
        1,
    ),
    (
        &["feb", "february", "фев", "февраль", "февраля", "februar"],
        2,
    ),
    (&["mar", "march", "мар", "март", "марта", "märz"], 3),
    (&["apr", "april", "апр", "апрель", "апреля"], 4),
    (&["may", "май", "мая", "mai"], 5),
    (&["jun", "june", "июн", "июнь", "июня", "juni"], 6),
    (&["jul", "july", "июл", "июль", "июля", "juli"], 7),
    (&["aug", "august", "авг", "август", "августа"], 8),
    (
        &[
            "sep",
            "sept",
            "september",
            "сен",
            "сент",
            "сентябрь",
            "сентября",
        ],
        9,
    ),
    (
        &[
            "oct",
            "october",
            "окт",
            "октябрь",
            "октября",
            "okt",
            "oktober",
        ],
        10,
    ),
    (&["nov", "november", "ноя", "нояб", "ноябрь", "ноября"], 11),
    (
        &[
            "dec",
            "december",
            "дек",
            "декабрь",
            "декабря",
            "dez",
            "dezember",
        ],
        12,
    ),
];

fn month_number(token: &str) -> Option<u32> {
    let key = token.to_lowercase();
    let key = key.trim_end_matches('.');
    MONTHS
        .iter()
        .find(|(names, _)| names.contains(&key))
        .map(|(_, number)| *number)
}

fn date_range_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        // A free-form word here eats "Engineer" in "Engineer 2019 - 2022".
        let month_names = MONTHS
            .iter()
            .flat_map(|(names, _)| names.iter().copied())
            .collect::<Vec<_>>()
            .join("|");
        let month = format!(r"(?:{month_names})\.?");
        let date = format!(r"(?:{month}\s+\d{{4}}\b|\d{{1,2}}[./]\d{{4}}\b|\d{{4}}[-./]\d{{1,2}}\b|\d{{4}}\b)");
        let present = r"(?:present|current|now|today|ongoing|till date|to date|настоящее время|по настоящее время|н\.?\s?в\.?|сейчас|наст\.?\s?время|heute)";
        Regex::new(&format!(
            r"(?i)\b(?P<start>{date})\s*(?:[-–—]+|to|until|till|по|bis)\s*(?P<end>{date}|(?P<present>{present}))"
        ))
        .expect("date range regex is valid")
    })
}

fn year_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"\b(19[5-9]\d|20[0-4]\d)\b").expect("year regex is valid"))
}

/// Parses a single date token to (year, month). Year-only dates use January for
/// starts and December for ends.
fn parse_date(token: &str, is_end: bool) -> Option<(i32, u32)> {
    let token = token.trim();
    let parts = token
        .split(|c: char| c.is_whitespace() || c == '.' || c == '/' || c == '-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    let (year, month) = match parts.as_slice() {
        [year] => (year.parse::<i32>().ok()?, if is_end { 12 } else { 1 }),
        [first, second] => {
            let is_year =
                |part: &str| part.len() == 4 && part.bytes().all(|byte| byte.is_ascii_digit());
            if is_year(first) {
                (first.parse::<i32>().ok()?, second.parse::<u32>().ok()?)
            } else if is_year(second) {
                let month = first.parse::<u32>().ok().or_else(|| month_number(first))?;
                (second.parse::<i32>().ok()?, month)
            } else {
                return None;
            }
        }
        _ => return None,
    };
    ((1950..=2100).contains(&year) && (1..=12).contains(&month)).then_some((year, month))
}

fn now_year_month() -> (i32, u32) {
    let text = unix_to_rfc3339(now_unix());
    let year = text[0..4].parse().unwrap_or(2026);
    let month = text[5..7].parse().unwrap_or(1);
    (year, month)
}

fn months_between(start: (i32, u32), end: (i32, u32)) -> u32 {
    let start_index = start.0 * 12 + i32::try_from(start.1).unwrap_or(1);
    let end_index = end.0 * 12 + i32::try_from(end.1).unwrap_or(1);
    u32::try_from(end_index - start_index + 1).unwrap_or(0)
}

fn split_title_company(text: &str) -> (Option<String>, Option<String>) {
    let cleaned = text
        .trim_matches(|c: char| {
            c.is_whitespace() || matches!(c, ',' | '|' | '-' | '–' | '—' | '(' | ')' | '•' | ':')
        })
        .to_owned();
    if cleaned.is_empty() {
        return (None, None);
    }
    for separator in [" at ", " @ ", " в компании ", " в "] {
        if let Some((title, company)) = cleaned.split_once(separator) {
            return (non_empty(title), non_empty(company));
        }
    }
    for separator in [" | ", " — ", " – ", " - ", ", "] {
        if let Some((left, right)) = cleaned.split_once(separator) {
            return (non_empty(left), non_empty(right));
        }
    }
    (non_empty(&cleaned), None)
}

fn strip_parenthesized(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut depth = 0_u32;
    for character in value.chars() {
        match character {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => output.push(character),
            _ => {}
        }
    }
    output
}

fn non_empty(value: &str) -> Option<String> {
    let trimmed = value
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | '|' | '-' | '–' | '—' | '•'))
        .to_owned();
    (!trimmed.is_empty() && trimmed.chars().count() <= 120).then_some(trimmed)
}

fn education_level(line: &str) -> Option<EducationLevel> {
    let lower = line.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    if has(&[
        "phd",
        "ph.d",
        "doctor of",
        "doctorate",
        "кандидат наук",
        "доктор наук",
        "аспирантура",
    ]) {
        Some(EducationLevel::Doctorate)
    } else if has(&[
        "master",
        "msc",
        "m.sc",
        "m.s.",
        "mba",
        "m.a.",
        "магистр",
        "магистратура",
    ]) {
        Some(EducationLevel::Master)
    } else if has(&[
        "bachelor",
        "bsc",
        "b.sc",
        "b.s.",
        "b.a.",
        "b.eng",
        "бакалавр",
        "специалист",
        "высшее",
    ]) {
        Some(EducationLevel::Bachelor)
    } else if has(&[
        "associate degree",
        "associate of",
        "колледж",
        "техникум",
        "среднее профессиональное",
    ]) {
        Some(EducationLevel::Associate)
    } else if has(&[
        "high school",
        "secondary school",
        "gymnasium",
        "школа",
        "лицей",
        "гимназия",
    ]) {
        Some(EducationLevel::Secondary)
    } else if has(&[
        "certificate",
        "certification",
        "bootcamp",
        "сертификат",
        "курс",
    ]) {
        Some(EducationLevel::Certificate)
    } else {
        None
    }
}

fn is_institution(line: &str) -> bool {
    let lower = line.to_lowercase();
    [
        "university",
        "universität",
        "universidad",
        "université",
        "institute",
        "college",
        "school of",
        "academy",
        "polytechnic",
        "университет",
        "институт",
        "академия",
        "колледж",
        "вуз",
        "мгу",
        "мгту",
        "спбгу",
        "мфти",
        "вшэ",
        "итмо",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

fn seniority_from_years(years: f64) -> Seniority {
    if years < 1.0 {
        Seniority::Intern
    } else if years < 3.0 {
        Seniority::Junior
    } else if years < 5.0 {
        Seniority::Middle
    } else {
        Seniority::Senior
    }
}

fn seniority_rank(value: Seniority) -> u8 {
    match value {
        Seniority::Intern => 0,
        Seniority::Junior => 1,
        Seniority::Middle => 2,
        Seniority::Senior => 3,
        Seniority::Lead | Seniority::Staff | Seniority::Manager => 4,
        Seniority::Principal | Seniority::Director => 5,
        Seniority::Executive => 6,
    }
}

/// Parses resume text into structured data.
pub(crate) fn parse_resume(text: &str) -> ParsedResume {
    let lines = text.lines().map(str::trim).collect::<Vec<_>>();
    let mut section = Section::Header;
    let mut sections = BTreeSet::new();
    let mut assigned = Vec::with_capacity(lines.len());
    for line in &lines {
        if let Some(found) = heading(line) {
            section = found;
            sections.insert(found.name().to_owned());
            assigned.push((Section::Other, *line, true));
            continue;
        }
        if let Some((found, content)) = line
            .split_once(':')
            .and_then(|(key, content)| heading(key).map(|found| (found, content.trim())))
        {
            section = found;
            sections.insert(found.name().to_owned());
            assigned.push((section, content, false));
            continue;
        }
        assigned.push((section, *line, false));
    }
    let has_experience_section = sections.contains("experience");

    // Without an explicit heading, only consider the introductory block.
    // Dates under education, certificates and personal projects are not employment.
    let today = now_year_month();
    let mut review_dates = false;
    let mut experience = Vec::new();
    for (index, (section, line, is_heading)) in assigned.iter().enumerate() {
        if *is_heading || line.is_empty() {
            continue;
        }
        let eligible = if has_experience_section {
            *section == Section::Experience
        } else {
            matches!(section, Section::Header | Section::Summary)
                && !(is_institution(line) && education_level(line).is_some())
        };
        if !eligible {
            continue;
        }
        let Some(captures) = date_range_regex().captures(line) else {
            continue;
        };
        let Some(start) = captures
            .name("start")
            .and_then(|value| parse_date(value.as_str(), false))
        else {
            review_dates = true;
            continue;
        };
        let end_text = captures
            .name("end")
            .map(|value| value.as_str())
            .unwrap_or_default();
        let current = captures.name("present").is_some();
        let end = if current {
            today
        } else if let Some(end) = parse_date(end_text, true) {
            end
        } else {
            review_dates = true;
            continue;
        };
        if end < start || start > today {
            review_dates = true;
            continue;
        }
        if end > today && (end.0 > today.0 || end_text.len() > 4) {
            review_dates = true;
        }
        let whole = captures.get(0).map(|value| value.range()).unwrap_or(0..0);
        let remainder =
            strip_parenthesized(&format!("{} {}", &line[..whole.start], &line[whole.end..]));
        let (mut title, mut company) = split_title_company(&remainder);
        if title.is_none() {
            // Common layout: "Title" / "Company" on the lines above the dates.
            let previous = (0..index)
                .rev()
                .map(|position| &assigned[position])
                .take_while(|(part, text, heading)| {
                    !heading
                        && part == section
                        && !text.starts_with('•')
                        && !date_range_regex().is_match(text)
                })
                .filter(|(_, text, _)| !text.is_empty())
                .take(2)
                .map(|(_, text, _)| *text)
                .collect::<Vec<_>>();
            if let Some(first) = previous.first() {
                let (left, right) = split_title_company(first);
                title = left;
                company = right;
                // LinkedIn exports put "Company" above "Title" above the dates.
                if company.is_none() {
                    if let Some(second) = previous.get(1).filter(|line| {
                        line.chars().count() <= 60
                            && !line.starts_with('•')
                            && date_range_regex().captures(line).is_none()
                    }) {
                        company = non_empty(second);
                    }
                }
            }
        }
        experience.push(ExperienceEntry {
            title,
            company,
            start: format!("{:04}-{:02}", start.0, start.1),
            end: (!current).then(|| format!("{:04}-{:02}", end.0, end.1)),
            current,
            months: months_between(start, end.min(today)),
        });
    }

    // Merge overlapping intervals for total experience.
    let mut intervals = experience
        .iter()
        .filter_map(|entry| {
            let start = parse_date(&entry.start, false)?;
            let end = entry
                .end
                .as_deref()
                .and_then(|value| parse_date(value, true))
                .unwrap_or(today)
                .min(today);
            Some((start.0 * 12 + start.1 as i32, end.0 * 12 + end.1 as i32))
        })
        .collect::<Vec<_>>();
    intervals.sort_unstable();
    let mut merged: Vec<(i32, i32)> = Vec::new();
    for (start, end) in intervals {
        match merged.last_mut() {
            Some(last) if start <= last.1 + 1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    let total_months: i32 = merged.iter().map(|(start, end)| end - start + 1).sum();
    let total_experience_years =
        (total_months > 0).then(|| (f64::from(total_months) / 12.0 * 10.0).round() / 10.0);

    // Education.
    let mut education = Vec::new();
    let education_lines = assigned
        .iter()
        .filter(|(section, line, heading)| {
            *section == Section::Education && !heading && !line.is_empty()
        })
        .map(|(_, line, _)| *line)
        .collect::<Vec<_>>();
    let mut pending: Option<EducationEntry> = None;
    for line in &education_lines {
        let level = education_level(line);
        let without_dates = year_regex().replace_all(line, "");
        let separated = [", ", " | ", " — ", " – ", " at ", " - "]
            .iter()
            .find_map(|separator| {
                let (left, right) = without_dates.split_once(separator)?;
                if is_institution(left) && education_level(right).is_some() {
                    Some((right, left))
                } else if is_institution(right) && education_level(left).is_some() {
                    Some((left, right))
                } else {
                    None
                }
            });
        let (degree, school) = separated.unwrap_or((&without_dates, &without_dates));
        let institution = is_institution(school).then(|| non_empty(school)).flatten();
        let year = year_regex()
            .find_iter(line)
            .filter_map(|value| value.as_str().parse::<u32>().ok())
            .max();
        if level.is_none() && institution.is_none() && year.is_none() {
            continue;
        }
        let entry = pending.get_or_insert(EducationEntry {
            level: None,
            degree: None,
            institution: None,
            year: None,
        });
        let complete = (level.is_some() && entry.level.is_some())
            || (institution.is_some() && entry.institution.is_some());
        if complete {
            education.push(pending.take().expect("pending entry exists"));
        }
        let entry = pending.get_or_insert(EducationEntry {
            level: None,
            degree: None,
            institution: None,
            year: None,
        });
        if level.is_some() {
            entry.level = level;
            entry.degree = non_empty(degree);
        }
        if institution.is_some() && entry.institution.is_none() {
            entry.institution = institution;
        }
        if year.is_some() {
            entry.year = year;
        }
    }
    if let Some(entry) = pending {
        education.push(entry);
    }

    // Skills: the whole text, with mentions counted.
    let tax = taxonomy();
    let mut skills = tax
        .extract(text)
        .into_iter()
        .filter_map(|hit| {
            let skill = tax.get(hit.index)?;
            Some(ResumeSkill {
                name: skill.name.clone(),
                category: skill.category,
                mentions: hit.count,
            })
        })
        .collect::<Vec<_>>();
    skills.sort_by(|left, right| {
        right
            .mentions
            .cmp(&left.mentions)
            .then(left.name.cmp(&right.name))
    });
    let languages = skills
        .iter()
        .filter(|skill| skill.category == SkillCategory::HumanLanguage)
        .map(|skill| skill.name.clone())
        .collect::<Vec<_>>();
    let skills = skills
        .into_iter()
        .filter(|skill| skill.category != SkillCategory::HumanLanguage)
        .collect::<Vec<_>>();

    // Headline: first short line of the header/summary that is not contact info.
    let headline = assigned
        .iter()
        .filter(|(section, line, heading)| {
            matches!(section, Section::Header | Section::Summary) && !heading && !line.is_empty()
        })
        .map(|(_, line, _)| *line)
        .skip(1)
        .find(|line| {
            line.chars().count() <= 90
                && !line.contains('@')
                && !line.chars().filter(char::is_ascii_digit).count().gt(&6)
                && !line.to_lowercase().contains("http")
        })
        .and_then(non_empty);

    let mut roles = Vec::new();
    for title in experience.iter().filter_map(|entry| entry.title.clone()) {
        if !roles
            .iter()
            .any(|known: &String| known.eq_ignore_ascii_case(&title))
        {
            roles.push(title);
        }
        if roles.len() == 3 {
            break;
        }
    }
    let title_seniority = experience
        .iter()
        .find(|entry| entry.current)
        .or_else(|| experience.first())
        .and_then(|entry| entry.title.as_deref())
        .and_then(infer_seniority);
    let years_seniority = total_experience_years.map(seniority_from_years);
    let seniority = match (title_seniority, years_seniority) {
        (Some(title), Some(years)) => Some(if seniority_rank(title) >= seniority_rank(years) {
            title
        } else {
            years
        }),
        (title, years) => title.or(years),
    };

    let mut warnings = Vec::new();
    if text.chars().count() >= MAX_RESUME_TEXT_CHARS {
        warnings.push("text_limit".to_owned());
    }
    if review_dates {
        warnings.push("review_dates".to_owned());
    }
    let word_count = u32::try_from(text.split_whitespace().count()).unwrap_or(u32::MAX);
    if word_count < 40 {
        warnings.push("little_text".to_owned());
    }
    if experience.is_empty() {
        warnings.push("no_experience_dates".to_owned());
    }
    if skills.is_empty() {
        warnings.push("no_skills".to_owned());
    }
    if education.is_empty() {
        warnings.push("no_education".to_owned());
    }
    ParsedResume {
        headline,
        skills,
        experience,
        education,
        languages,
        total_experience_years,
        seniority,
        roles,
        sections: sections.into_iter().collect(),
        warnings,
        word_count,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::{extract_text_from_bytes, parse_date, parse_resume, EducationLevel, ResumeFormat};
    use crate::search::dto::Seniority;

    const ENGLISH: &str = "Jane Doe\nSenior Backend Engineer\njane@example.com | +1 555 123 4567\n\nSummary\nBackend engineer focused on Python and distributed systems.\n\nExperience\nSenior Backend Engineer at Acme Corp\nJan 2021 – Present\n• Built Django and PostgreSQL services on AWS with Docker and Kubernetes.\nBackend Developer | Beta Inc\n03/2018 - 12/2020\n• Maintained REST APIs in Python and Redis.\n\nEducation\nBSc in Computer Science\nUniversity of Toronto, 2017\n\nLanguages\nEnglish, German\n";

    const RUSSIAN: &str = "Иван Петров\nАналитик данных\n\nОпыт работы\nАналитик данных — ООО Ромашка\nсентябрь 2020 — по настоящее время\nSQL, Tableau, Python, A/B тесты\nМладший аналитик, ООО Лютик\n2018 - 2020\nExcel и отчёты\n\nОбразование\nМагистр, прикладная математика\nМГУ, 2018\n\nНавыки\nSQL, Power BI, статистика\n\nЯзыки\nАнглийский язык — B2\n";

    #[test]
    fn english_resume_yields_experience_education_skills_and_seniority() {
        let parsed = parse_resume(ENGLISH);
        assert_eq!(parsed.experience.len(), 2, "{:?}", parsed.experience);
        let current = &parsed.experience[0];
        assert!(current.current);
        assert_eq!(current.title.as_deref(), Some("Senior Backend Engineer"));
        assert_eq!(current.company.as_deref(), Some("Acme Corp"));
        assert_eq!(current.start, "2021-01");
        let previous = &parsed.experience[1];
        assert_eq!(previous.title.as_deref(), Some("Backend Developer"));
        assert_eq!(previous.company.as_deref(), Some("Beta Inc"));
        assert_eq!(previous.months, 34);
        assert!(parsed
            .total_experience_years
            .is_some_and(|years| years > 8.0));
        assert_eq!(parsed.seniority, Some(Seniority::Senior));
        let names = parsed
            .skills
            .iter()
            .map(|skill| skill.name.as_str())
            .collect::<Vec<_>>();
        for expected in [
            "Python",
            "Django",
            "PostgreSQL",
            "AWS",
            "Docker",
            "Kubernetes",
            "Redis",
            "REST APIs",
        ] {
            assert!(names.contains(&expected), "missing {expected}: {names:?}");
        }
        assert_eq!(parsed.languages, vec!["English", "German"]);
        assert_eq!(parsed.education.len(), 1);
        assert_eq!(parsed.education[0].level, Some(EducationLevel::Bachelor));
        assert_eq!(parsed.education[0].year, Some(2017));
        assert!(parsed.education[0]
            .institution
            .as_deref()
            .is_some_and(|value| value.contains("Toronto")));
        assert_eq!(parsed.headline.as_deref(), Some("Senior Backend Engineer"));
        assert!(parsed.sections.contains(&"experience".to_owned()));
    }

    #[test]
    fn russian_resume_with_month_names_and_present() {
        let parsed = parse_resume(RUSSIAN);
        assert_eq!(parsed.experience.len(), 2, "{:?}", parsed.experience);
        assert!(parsed.experience[0].current);
        assert_eq!(parsed.experience[0].start, "2020-09");
        assert_eq!(
            parsed.experience[0].title.as_deref(),
            Some("Аналитик данных")
        );
        assert_eq!(parsed.experience[0].company.as_deref(), Some("ООО Ромашка"));
        assert_eq!(parsed.experience[1].months, 36);
        let names = parsed
            .skills
            .iter()
            .map(|skill| skill.name.as_str())
            .collect::<Vec<_>>();
        for expected in [
            "SQL",
            "Tableau",
            "Python",
            "Power BI",
            "Statistics",
            "A/B Testing",
            "Excel",
        ] {
            assert!(names.contains(&expected), "missing {expected}: {names:?}");
        }
        assert_eq!(parsed.education[0].level, Some(EducationLevel::Master));
        assert_eq!(parsed.languages, vec!["English"]);
    }

    #[test]
    fn date_tokens_cover_common_formats() {
        assert_eq!(parse_date("Jan 2021", false), Some((2021, 1)));
        assert_eq!(parse_date("03/2018", false), Some((2018, 3)));
        assert_eq!(parse_date("2019-11", false), Some((2019, 11)));
        assert_eq!(parse_date("2020", true), Some((2020, 12)));
        assert_eq!(parse_date("сентября 2020", false), Some((2020, 9)));
        assert_eq!(parse_date("present", true), None);
    }

    #[test]
    fn real_pdf_and_docx_files_parse_end_to_end() {
        use crate::{documents, user::UserStore};

        const PDF: &[u8] = include_bytes!("../../../../tests/fixtures/resumes/resume-sample.pdf");
        const DOCX: &[u8] = include_bytes!("../../../../tests/fixtures/resumes/resume-sample.docx");
        let directory = tempfile::tempdir().expect("temp");
        let store = UserStore::for_test(directory.path().join("user.sqlite"));
        let connection = store.connection().expect("connection");
        for (name, expected, bytes) in [
            ("CV.PDF", ResumeFormat::Pdf, PDF),
            ("CV.docx", ResumeFormat::Docx, DOCX),
        ] {
            let path = directory.path().join(name);
            std::fs::write(&path, bytes).expect("write synthetic fixture");
            let (format, text) = super::extract_text(&path).expect("fixture should extract");
            assert_eq!(format, expected);
            let parsed = parse_resume(&text);
            let saved =
                documents::save_resume(&connection, name, format, &text, &parsed).expect("save");
            assert_eq!(
                documents::primary_resume(&connection).expect("read back"),
                Some(saved)
            );
            assert_eq!(
                parsed.experience.len(),
                2,
                "{format:?}: {:?}\n{text}",
                parsed.experience
            );
            assert_eq!(
                parsed.experience[0].company.as_deref(),
                Some("Acme Corp"),
                "{format:?}"
            );
            assert_eq!(
                parsed.education[0].level,
                Some(EducationLevel::Bachelor),
                "{format:?}"
            );
            assert!(
                parsed.skills.iter().any(|skill| skill.name == "Kubernetes"),
                "{format:?}"
            );
            assert_eq!(parsed.languages, vec!["English", "German"], "{format:?}");
        }
        assert_eq!(documents::list_resumes(&connection).expect("list").len(), 2);
        let docx = extract_text_from_bytes(ResumeFormat::Docx, DOCX).expect("docx");
        assert!(
            docx.contains("Rust, Terraform"),
            "table cells are extracted"
        );
    }

    #[test]
    fn inline_sections_and_dates_do_not_count_projects_or_overlapping_work_twice() {
        let parsed = parse_resume(
            "## Experience\nDeveloper at Acme 2019 - 2021\nAnalyst | Other 2020 - 2022\n\
             Projects: Coursework 2012 - 2017\nEducation: BSc Maths, Test University, 2018\n\
             Skills: Python, SQL",
        );
        assert_eq!(parsed.experience.len(), 2);
        assert_eq!(parsed.experience[0].company.as_deref(), Some("Acme"));
        assert_eq!(parsed.total_experience_years, Some(4.0));
        assert_eq!(parsed.education[0].degree.as_deref(), Some("BSc Maths"));
        assert_eq!(
            parsed.education[0].institution.as_deref(),
            Some("Test University")
        );
        assert_eq!(parsed.education[0].year, Some(2018));
        let student =
            parse_resume("Projects\nDemo app 2018 - 2020\nEducation: BSc, Test University");
        assert!(student.experience.is_empty());
    }

    #[test]
    fn invalid_month_and_future_dates_are_not_current_employment() {
        let parsed = parse_resume("Опыт работы:\nАналитик 2019 - 13/2021\nИнженер 2097 - 2099");
        assert!(parsed.experience.is_empty());
        assert!(parsed.total_experience_years.is_none());
        assert!(parsed.warnings.iter().any(|w| w == "review_dates"));
    }

    #[test]
    fn empty_corrupt_and_oversized_input_are_rejected_and_utf16_is_readable() {
        let bytes = "\u{feff}Навыки:\rSQL"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        assert_eq!(
            extract_text_from_bytes(ResumeFormat::Txt, &bytes).expect("UTF-16LE"),
            "Навыки:\nSQL"
        );
        for bytes in [&b"  "[..], b"\xff\xfe\x41", b"\x80", b"bad\0file"] {
            assert!(extract_text_from_bytes(ResumeFormat::Txt, bytes).is_err());
        }
        let oversized = vec![0_u8; super::MAX_RESUME_BYTES as usize + 1];
        assert!(extract_text_from_bytes(ResumeFormat::Docx, &oversized).is_err());
        let long = "ю".repeat(super::MAX_RESUME_TEXT_CHARS + 10);
        let limited = extract_text_from_bytes(ResumeFormat::Txt, long.as_bytes()).expect("limited");
        assert_eq!(limited.chars().count(), super::MAX_RESUME_TEXT_CHARS);
        assert!(parse_resume(&limited)
            .warnings
            .iter()
            .any(|w| w == "text_limit"));
    }

    #[test]
    fn docx_and_txt_extraction() {
        let mut buffer = Vec::new();
        {
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(&mut buffer));
            writer
                .start_file(
                    "word/document.xml",
                    zip::write::SimpleFileOptions::default(),
                )
                .expect("start");
            writer
                .write_all(br#"<?xml version="1.0"?><w:document xmlns:w="x"><w:body><w:p><w:r><w:t>Skills</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">Rust &amp; </w:t></w:r><w:r><w:t>SQL</w:t></w:r></w:p></w:body></w:document>"#)
                .expect("write");
            writer.finish().expect("finish");
        }
        let text = extract_text_from_bytes(ResumeFormat::Docx, &buffer).expect("docx");
        assert_eq!(text, "Skills\nRust & SQL");
        assert_eq!(
            extract_text_from_bytes(ResumeFormat::Txt, b"  Hello\r\n\r\n\r\nWorld ").expect("txt"),
            "Hello\n\nWorld"
        );
        assert!(extract_text_from_bytes(ResumeFormat::Pdf, b"not a pdf").is_err());
        assert!(extract_text_from_bytes(ResumeFormat::Docx, b"not a zip").is_err());
    }
}
