//! Text helpers shared by the sync engine and resume import: HTML to plain text,
//! entity decoding and normalisation used for deduplication keys.

use unicode_normalization::UnicodeNormalization;

pub(crate) const MAX_DESCRIPTION_CHARS: usize = 60_000;

const BLOCK_TAGS: [&str; 22] = [
    "p",
    "div",
    "br",
    "li",
    "ul",
    "ol",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "tr",
    "table",
    "section",
    "article",
    "header",
    "footer",
    "blockquote",
    "pre",
    "hr",
    "dd",
];

/// Decodes HTML entities (named subset plus numeric forms).
pub(crate) fn decode_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_owned();
    }
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(position) = rest.find('&') {
        output.push_str(&rest[..position]);
        rest = &rest[position..];
        let Some(end) = rest[1..].find(';').map(|index| index + 1) else {
            output.push_str(rest);
            return output;
        };
        if end > 12 {
            output.push('&');
            rest = &rest[1..];
            continue;
        }
        let entity = &rest[1..end];
        let decoded = if let Some(number) = entity.strip_prefix('#') {
            let value = if let Some(hex) = number
                .strip_prefix('x')
                .or_else(|| number.strip_prefix('X'))
            {
                u32::from_str_radix(hex, 16).ok()
            } else {
                number.parse::<u32>().ok()
            };
            value.and_then(char::from_u32).map(String::from)
        } else {
            named_entity(entity).map(str::to_owned)
        };
        match decoded {
            Some(value) => {
                output.push_str(&value);
                rest = &rest[end + 1..];
            }
            None => {
                output.push('&');
                rest = &rest[1..];
            }
        }
    }
    output.push_str(rest);
    output
}

fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" | "#39" => "'",
        "nbsp" => " ",
        "ndash" => "–",
        "mdash" => "—",
        "hellip" => "…",
        "rsquo" | "lsquo" => "'",
        "rdquo" | "ldquo" => "\"",
        "bull" | "middot" => "•",
        "euro" => "€",
        "pound" => "£",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "times" => "×",
        "laquo" => "«",
        "raquo" => "»",
        "uuml" => "ü",
        "ouml" => "ö",
        "auml" => "ä",
        "Uuml" => "Ü",
        "Ouml" => "Ö",
        "Auml" => "Ä",
        "szlig" => "ß",
        "eacute" => "é",
        "egrave" => "è",
        "agrave" => "à",
        "ccedil" => "ç",
        "ntilde" => "ñ",
        _ => return None,
    })
}

/// Converts an HTML fragment to readable plain text. Block elements become line
/// breaks, list items become bullets, scripts and styles are dropped.
pub(crate) fn html_to_text(input: &str) -> String {
    // Some APIs (Greenhouse) return HTML that is itself entity-escaped.
    let source = if input.contains("&lt;") && !input.contains('<') {
        decode_entities(input)
    } else {
        input.to_owned()
    };
    let mut output = String::with_capacity(source.len());
    let mut chars = source.char_indices().peekable();
    let mut skip_until: Option<&'static str> = None;
    while let Some((index, character)) = chars.next() {
        if character != '<' {
            if skip_until.is_none() {
                output.push(character);
            }
            continue;
        }
        let Some(close) = source[index..].find('>') else {
            break;
        };
        let tag = &source[index + 1..index + close];
        while chars
            .peek()
            .is_some_and(|(position, _)| *position <= index + close)
        {
            chars.next();
        }
        let lower = tag.trim().to_ascii_lowercase();
        let closing = lower.starts_with('/');
        let name = lower
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .next()
            .unwrap_or_default()
            .to_owned();
        if let Some(waiting) = skip_until {
            if closing && name == waiting {
                skip_until = None;
            }
            continue;
        }
        match name.as_str() {
            "script" if !closing => skip_until = Some("script"),
            "style" if !closing => skip_until = Some("style"),
            "li" if !closing => output.push_str("\n• "),
            "li" => {}
            name if BLOCK_TAGS.contains(&name) => output.push('\n'),
            "td" | "th" if closing => output.push_str("  "),
            _ => {}
        }
    }
    let decoded = decode_entities(&output);
    tidy_text(&decoded)
}

/// Collapses whitespace, keeps at most one blank line and trims every line.
pub(crate) fn tidy_text(input: &str) -> String {
    let mut lines = Vec::new();
    let mut blank = 0;
    for raw in input.replace('\r', "").split('\n') {
        let line = raw
            .replace('\u{a0}', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if line.is_empty() || line == "•" {
            blank += 1;
            continue;
        }
        if blank > 0 && !lines.is_empty() {
            lines.push(String::new());
        }
        blank = 0;
        lines.push(line);
    }
    let mut text = lines.join("\n");
    if text.chars().count() > MAX_DESCRIPTION_CHARS {
        text = text.chars().take(MAX_DESCRIPTION_CHARS).collect();
        text.push('…');
    }
    text
}

/// Lowercase alphanumeric tokens joined by single spaces (NFKC, diacritics kept).
pub(crate) fn normalize_key(value: &str) -> String {
    value
        .nfkc()
        .collect::<String>()
        .to_lowercase()
        .chars()
        .map(|character| {
            if character.is_alphanumeric() {
                character
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

const COMPANY_SUFFIXES: [&str; 14] = [
    "inc",
    "llc",
    "ltd",
    "limited",
    "gmbh",
    "corp",
    "corporation",
    "co",
    "plc",
    "ag",
    "sa",
    "bv",
    "srl",
    "oy",
];

/// Company name normalised for duplicate detection ("Acme, Inc." == "ACME").
pub(crate) fn normalize_company(value: &str) -> String {
    let key = normalize_key(value);
    let mut words = key.split(' ').collect::<Vec<_>>();
    while words.len() > 1
        && words
            .last()
            .is_some_and(|word| COMPANY_SUFFIXES.contains(word))
    {
        words.pop();
    }
    words.join(" ")
}

/// Title normalised for duplicate detection: drops bracketed qualifiers such as
/// "(Remote)" and gender markers such as "(m/w/d)".
pub(crate) fn normalize_title(value: &str) -> String {
    let mut cleaned = String::with_capacity(value.len());
    let mut depth = 0_u32;
    for character in value.chars() {
        match character {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => cleaned.push(character),
            _ => {}
        }
    }
    let key = normalize_key(&cleaned);
    key.split(' ')
        .filter(|word| {
            !matches!(
                *word,
                "remote" | "hybrid" | "m" | "w" | "d" | "f" | "x" | "all" | "genders"
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::{decode_entities, html_to_text, normalize_company, normalize_title};

    #[test]
    fn html_becomes_readable_text() {
        let text = html_to_text(
            "<h3>About</h3><p>We build&nbsp;tools &amp; things.</p><ul><li>Rust</li><li>SQL</li></ul><script>alert(1)</script><p>Done</p>",
        );
        assert_eq!(
            text,
            "About\n\nWe build tools & things.\n\n• Rust\n• SQL\n\nDone"
        );
    }

    #[test]
    fn escaped_html_from_greenhouse_is_decoded_first() {
        let text =
            html_to_text("&lt;p&gt;Hello &amp;amp; welcome&lt;/p&gt;&lt;p&gt;Second&lt;/p&gt;");
        assert_eq!(text, "Hello & welcome\n\nSecond");
    }

    #[test]
    fn entities_cover_numeric_and_unknown_forms() {
        assert_eq!(
            decode_entities("&#8212; &#x41; &unknown; & alone"),
            "— A &unknown; & alone"
        );
    }

    #[test]
    fn dedup_normalisation_ignores_legal_suffixes_and_qualifiers() {
        assert_eq!(normalize_company("Acme, Inc."), "acme");
        assert_eq!(normalize_company("ACME"), "acme");
        assert_eq!(
            normalize_title("Senior Engineer (Remote) – Platform"),
            "senior engineer platform"
        );
        assert_eq!(normalize_title("Entwickler (m/w/d)"), "entwickler");
    }
}
