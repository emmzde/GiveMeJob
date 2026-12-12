//! Offline location parsing for vacancies coming from public job APIs.
//! Maps free-form location strings to ISO 3166-1 alpha-2 country codes.

use std::{collections::HashMap, sync::OnceLock};

use crate::textutil::normalize_key;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ParsedLocation {
    pub(crate) country: Option<String>,
    pub(crate) city: Option<String>,
    pub(crate) remote: bool,
}

const COUNTRIES: &[(&str, &[&str])] = &[
    (
        "US",
        &[
            "united states",
            "united states of america",
            "usa",
            "us",
            "u s",
            "u s a",
            "america",
            "сша",
        ],
    ),
    (
        "GB",
        &[
            "united kingdom",
            "uk",
            "u k",
            "great britain",
            "england",
            "scotland",
            "wales",
            "northern ireland",
            "britain",
            "великобритания",
        ],
    ),
    ("CA", &["canada", "канада"]),
    ("DE", &["germany", "deutschland", "германия"]),
    ("FR", &["france", "франция"]),
    ("ES", &["spain", "españa", "espana", "испания"]),
    ("IT", &["italy", "italia", "италия"]),
    ("PT", &["portugal", "португалия"]),
    (
        "NL",
        &[
            "netherlands",
            "the netherlands",
            "holland",
            "nederland",
            "нидерланды",
        ],
    ),
    ("BE", &["belgium", "бельгия"]),
    ("CH", &["switzerland", "schweiz", "швейцария"]),
    ("AT", &["austria", "österreich", "osterreich", "австрия"]),
    ("IE", &["ireland", "ирландия"]),
    ("SE", &["sweden", "швеция"]),
    ("NO", &["norway", "норвегия"]),
    ("DK", &["denmark", "дания"]),
    ("FI", &["finland", "финляндия"]),
    ("IS", &["iceland"]),
    ("PL", &["poland", "polska", "польша"]),
    ("CZ", &["czech republic", "czechia", "чехия"]),
    ("SK", &["slovakia"]),
    ("HU", &["hungary", "венгрия"]),
    ("RO", &["romania", "румыния"]),
    ("BG", &["bulgaria", "болгария"]),
    ("GR", &["greece", "греция"]),
    ("HR", &["croatia"]),
    ("SI", &["slovenia"]),
    ("RS", &["serbia", "сербия"]),
    ("BA", &["bosnia and herzegovina", "bosnia"]),
    ("ME", &["montenegro", "черногория"]),
    ("MK", &["north macedonia", "macedonia"]),
    ("AL", &["albania"]),
    ("EE", &["estonia", "эстония"]),
    ("LV", &["latvia", "латвия"]),
    ("LT", &["lithuania", "литва"]),
    ("UA", &["ukraine", "украина"]),
    ("BY", &["belarus", "беларусь"]),
    ("MD", &["moldova"]),
    ("RU", &["russia", "russian federation", "россия", "рф"]),
    ("GE", &["georgia", "грузия"]),
    ("AM", &["armenia", "армения"]),
    ("AZ", &["azerbaijan", "азербайджан"]),
    ("KZ", &["kazakhstan", "казахстан"]),
    ("UZ", &["uzbekistan", "узбекистан"]),
    ("KG", &["kyrgyzstan", "киргизия", "кыргызстан"]),
    ("TR", &["turkey", "türkiye", "turkiye", "турция"]),
    ("CY", &["cyprus", "кипр"]),
    ("MT", &["malta"]),
    ("LU", &["luxembourg"]),
    ("IL", &["israel", "израиль"]),
    (
        "AE",
        &["united arab emirates", "uae", "u a e", "оаэ", "emirates"],
    ),
    ("SA", &["saudi arabia", "ksa"]),
    ("QA", &["qatar"]),
    ("KW", &["kuwait"]),
    ("BH", &["bahrain"]),
    ("OM", &["oman"]),
    ("JO", &["jordan"]),
    ("LB", &["lebanon"]),
    ("EG", &["egypt", "египет"]),
    ("MA", &["morocco"]),
    ("TN", &["tunisia"]),
    ("DZ", &["algeria"]),
    ("NG", &["nigeria"]),
    ("GH", &["ghana"]),
    ("KE", &["kenya"]),
    ("ZA", &["south africa", "юар"]),
    ("ET", &["ethiopia"]),
    ("RW", &["rwanda"]),
    ("UG", &["uganda"]),
    ("TZ", &["tanzania"]),
    ("IN", &["india", "индия"]),
    ("PK", &["pakistan"]),
    ("BD", &["bangladesh"]),
    ("LK", &["sri lanka"]),
    ("NP", &["nepal"]),
    ("CN", &["china", "prc", "китай"]),
    ("HK", &["hong kong"]),
    ("TW", &["taiwan"]),
    ("JP", &["japan", "япония"]),
    (
        "KR",
        &["south korea", "korea", "republic of korea", "корея"],
    ),
    ("SG", &["singapore", "сингапур"]),
    ("MY", &["malaysia", "малайзия"]),
    ("TH", &["thailand", "таиланд"]),
    ("VN", &["vietnam", "viet nam", "вьетнам"]),
    ("PH", &["philippines", "филиппины"]),
    ("ID", &["indonesia", "индонезия"]),
    ("AU", &["australia", "австралия"]),
    ("NZ", &["new zealand"]),
    ("MX", &["mexico", "méxico", "мексика"]),
    ("BR", &["brazil", "brasil", "бразилия"]),
    ("AR", &["argentina", "аргентина"]),
    ("CL", &["chile", "чили"]),
    ("CO", &["colombia", "колумбия"]),
    ("PE", &["peru", "перу"]),
    ("UY", &["uruguay"]),
    ("PY", &["paraguay"]),
    ("BO", &["bolivia"]),
    ("EC", &["ecuador"]),
    ("VE", &["venezuela"]),
    ("CR", &["costa rica"]),
    ("PA", &["panama"]),
    ("GT", &["guatemala"]),
    ("DO", &["dominican republic"]),
    ("PR", &["puerto rico"]),
    ("JM", &["jamaica"]),
];

const US_STATES: &[(&str, &str)] = &[
    ("AL", "alabama"),
    ("AK", "alaska"),
    ("AZ", "arizona"),
    ("AR", "arkansas"),
    ("CA", "california"),
    ("CO", "colorado"),
    ("CT", "connecticut"),
    ("DE", "delaware"),
    ("FL", "florida"),
    ("GA", "georgia"),
    ("HI", "hawaii"),
    ("ID", "idaho"),
    ("IL", "illinois"),
    ("IN", "indiana"),
    ("IA", "iowa"),
    ("KS", "kansas"),
    ("KY", "kentucky"),
    ("LA", "louisiana"),
    ("ME", "maine"),
    ("MD", "maryland"),
    ("MA", "massachusetts"),
    ("MI", "michigan"),
    ("MN", "minnesota"),
    ("MS", "mississippi"),
    ("MO", "missouri"),
    ("MT", "montana"),
    ("NE", "nebraska"),
    ("NV", "nevada"),
    ("NH", "new hampshire"),
    ("NJ", "new jersey"),
    ("NM", "new mexico"),
    ("NY", "new york"),
    ("NC", "north carolina"),
    ("ND", "north dakota"),
    ("OH", "ohio"),
    ("OK", "oklahoma"),
    ("OR", "oregon"),
    ("PA", "pennsylvania"),
    ("RI", "rhode island"),
    ("SC", "south carolina"),
    ("SD", "south dakota"),
    ("TN", "tennessee"),
    ("TX", "texas"),
    ("UT", "utah"),
    ("VT", "vermont"),
    ("VA", "virginia"),
    ("WA", "washington"),
    ("WV", "west virginia"),
    ("WI", "wisconsin"),
    ("WY", "wyoming"),
    ("DC", "district of columbia"),
];

const CA_PROVINCES: &[(&str, &str)] = &[
    ("ON", "ontario"),
    ("QC", "quebec"),
    ("BC", "british columbia"),
    ("AB", "alberta"),
    ("MB", "manitoba"),
    ("SK", "saskatchewan"),
    ("NS", "nova scotia"),
    ("NB", "new brunswick"),
    ("NL", "newfoundland and labrador"),
    ("PE", "prince edward island"),
];

const CITIES: &[(&str, &str)] = &[
    ("new york city", "US"),
    ("nyc", "US"),
    ("san francisco", "US"),
    ("los angeles", "US"),
    ("seattle", "US"),
    ("austin", "US"),
    ("boston", "US"),
    ("chicago", "US"),
    ("denver", "US"),
    ("atlanta", "US"),
    ("miami", "US"),
    ("dallas", "US"),
    ("houston", "US"),
    ("san diego", "US"),
    ("san jose", "US"),
    ("palo alto", "US"),
    ("mountain view", "US"),
    ("menlo park", "US"),
    ("sunnyvale", "US"),
    ("redmond", "US"),
    ("portland", "US"),
    ("philadelphia", "US"),
    ("phoenix", "US"),
    ("salt lake city", "US"),
    ("raleigh", "US"),
    ("nashville", "US"),
    ("pittsburgh", "US"),
    ("minneapolis", "US"),
    ("detroit", "US"),
    ("costa mesa", "US"),
    ("arlington", "US"),
    ("reston", "US"),
    ("mclean", "US"),
    ("bay area", "US"),
    ("london", "GB"),
    ("manchester", "GB"),
    ("edinburgh", "GB"),
    ("cambridge", "GB"),
    ("bristol", "GB"),
    ("birmingham", "GB"),
    ("leeds", "GB"),
    ("glasgow", "GB"),
    ("oxford", "GB"),
    ("toronto", "CA"),
    ("vancouver", "CA"),
    ("montreal", "CA"),
    ("montréal", "CA"),
    ("ottawa", "CA"),
    ("calgary", "CA"),
    ("waterloo", "CA"),
    ("berlin", "DE"),
    ("munich", "DE"),
    ("münchen", "DE"),
    ("hamburg", "DE"),
    ("frankfurt", "DE"),
    ("cologne", "DE"),
    ("köln", "DE"),
    ("koln", "DE"),
    ("düsseldorf", "DE"),
    ("dusseldorf", "DE"),
    ("stuttgart", "DE"),
    ("leipzig", "DE"),
    ("dresden", "DE"),
    ("hannover", "DE"),
    ("nürnberg", "DE"),
    ("nuremberg", "DE"),
    ("bremen", "DE"),
    ("essen", "DE"),
    ("dortmund", "DE"),
    ("bonn", "DE"),
    ("karlsruhe", "DE"),
    ("mannheim", "DE"),
    ("heidelberg", "DE"),
    ("paris", "FR"),
    ("lyon", "FR"),
    ("marseille", "FR"),
    ("toulouse", "FR"),
    ("madrid", "ES"),
    ("barcelona", "ES"),
    ("valencia", "ES"),
    ("málaga", "ES"),
    ("malaga", "ES"),
    ("lisbon", "PT"),
    ("lisboa", "PT"),
    ("porto", "PT"),
    ("amsterdam", "NL"),
    ("rotterdam", "NL"),
    ("utrecht", "NL"),
    ("eindhoven", "NL"),
    ("the hague", "NL"),
    ("brussels", "BE"),
    ("zurich", "CH"),
    ("zürich", "CH"),
    ("geneva", "CH"),
    ("basel", "CH"),
    ("vienna", "AT"),
    ("wien", "AT"),
    ("dublin", "IE"),
    ("stockholm", "SE"),
    ("oslo", "NO"),
    ("copenhagen", "DK"),
    ("helsinki", "FI"),
    ("warsaw", "PL"),
    ("warszawa", "PL"),
    ("krakow", "PL"),
    ("kraków", "PL"),
    ("wroclaw", "PL"),
    ("wrocław", "PL"),
    ("gdansk", "PL"),
    ("poznan", "PL"),
    ("prague", "CZ"),
    ("praha", "CZ"),
    ("brno", "CZ"),
    ("budapest", "HU"),
    ("bucharest", "RO"),
    ("cluj napoca", "RO"),
    ("sofia", "BG"),
    ("athens", "GR"),
    ("zagreb", "HR"),
    ("belgrade", "RS"),
    ("tallinn", "EE"),
    ("riga", "LV"),
    ("vilnius", "LT"),
    ("kyiv", "UA"),
    ("kiev", "UA"),
    ("lviv", "UA"),
    ("minsk", "BY"),
    ("moscow", "RU"),
    ("москва", "RU"),
    ("saint petersburg", "RU"),
    ("санкт петербург", "RU"),
    ("tbilisi", "GE"),
    ("yerevan", "AM"),
    ("baku", "AZ"),
    ("almaty", "KZ"),
    ("astana", "KZ"),
    ("tashkent", "UZ"),
    ("istanbul", "TR"),
    ("ankara", "TR"),
    ("limassol", "CY"),
    ("nicosia", "CY"),
    ("tel aviv", "IL"),
    ("dubai", "AE"),
    ("abu dhabi", "AE"),
    ("riyadh", "SA"),
    ("doha", "QA"),
    ("cairo", "EG"),
    ("lagos", "NG"),
    ("nairobi", "KE"),
    ("cape town", "ZA"),
    ("johannesburg", "ZA"),
    ("bangalore", "IN"),
    ("bengaluru", "IN"),
    ("mumbai", "IN"),
    ("delhi", "IN"),
    ("new delhi", "IN"),
    ("hyderabad", "IN"),
    ("pune", "IN"),
    ("chennai", "IN"),
    ("gurgaon", "IN"),
    ("gurugram", "IN"),
    ("noida", "IN"),
    ("kolkata", "IN"),
    ("karachi", "PK"),
    ("lahore", "PK"),
    ("beijing", "CN"),
    ("shanghai", "CN"),
    ("shenzhen", "CN"),
    ("hangzhou", "CN"),
    ("taipei", "TW"),
    ("tokyo", "JP"),
    ("osaka", "JP"),
    ("seoul", "KR"),
    ("kuala lumpur", "MY"),
    ("bangkok", "TH"),
    ("ho chi minh city", "VN"),
    ("hanoi", "VN"),
    ("manila", "PH"),
    ("jakarta", "ID"),
    ("sydney", "AU"),
    ("melbourne", "AU"),
    ("brisbane", "AU"),
    ("perth", "AU"),
    ("auckland", "NZ"),
    ("wellington", "NZ"),
    ("mexico city", "MX"),
    ("guadalajara", "MX"),
    ("monterrey", "MX"),
    ("são paulo", "BR"),
    ("sao paulo", "BR"),
    ("rio de janeiro", "BR"),
    ("buenos aires", "AR"),
    ("santiago", "CL"),
    ("bogota", "CO"),
    ("bogotá", "CO"),
    ("medellin", "CO"),
    ("medellín", "CO"),
    ("lima", "PE"),
    ("montevideo", "UY"),
];

const REGIONS_WITHOUT_COUNTRY: [&str; 14] = [
    "worldwide",
    "anywhere",
    "global",
    "emea",
    "europe",
    "eu",
    "apac",
    "asia",
    "latam",
    "americas",
    "north america",
    "south america",
    "africa",
    "middle east",
];

struct GeoIndex {
    countries: HashMap<String, &'static str>,
    states: HashMap<String, &'static str>,
    state_names: HashMap<String, &'static str>,
    cities: HashMap<String, &'static str>,
}

fn index() -> &'static GeoIndex {
    static INDEX: OnceLock<GeoIndex> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut countries = HashMap::new();
        for (code, names) in COUNTRIES {
            for name in *names {
                countries.insert(normalize_key(name), *code);
            }
        }
        let mut states = HashMap::new();
        let mut state_names = HashMap::new();
        for (code, name) in US_STATES {
            states.insert(code.to_ascii_lowercase(), "US");
            state_names.insert(normalize_key(name), "US");
        }
        for (code, name) in CA_PROVINCES {
            states.entry(code.to_ascii_lowercase()).or_insert("CA");
            state_names.insert(normalize_key(name), "CA");
        }
        let cities = CITIES
            .iter()
            .map(|(city, code)| (normalize_key(city), *code))
            .collect();
        GeoIndex {
            countries,
            states,
            state_names,
            cities,
        }
    })
}

/// Valid ISO country code known to the parser.
pub(crate) fn is_known_country(code: &str) -> bool {
    COUNTRIES.iter().any(|(known, _)| *known == code)
}

pub(crate) fn country_from_name(value: &str) -> Option<&'static str> {
    let key = normalize_key(value);
    if key.len() == 2 {
        let upper = key.to_ascii_uppercase();
        if let Some((code, _)) = COUNTRIES.iter().find(|(code, _)| *code == upper) {
            return Some(code);
        }
    }
    index().countries.get(&key).copied()
}

pub(crate) fn parse_location(text: &str) -> ParsedLocation {
    let mut parsed = ParsedLocation::default();
    let lower = text.to_lowercase();
    if [
        "remote",
        "anywhere",
        "worldwide",
        "удалённ",
        "удаленн",
        "home office",
        "work from home",
    ]
    .iter()
    .any(|keyword| lower.contains(keyword))
    {
        parsed.remote = true;
    }
    let geo = index();
    let parts = text
        .split([',', '|', ';', '/', '·', '(', ')', '–', '—', '\n'])
        .flat_map(|part| part.split(" - "))
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();

    let mut city_candidate: Option<String> = None;
    for (position, part) in parts.iter().enumerate() {
        let key = normalize_key(part);
        let stripped = key
            .trim_start_matches("remote ")
            .trim_end_matches(" remote")
            .trim_end_matches(" only")
            .trim()
            .to_owned();
        if stripped.is_empty()
            || stripped == "remote"
            || stripped == "hybrid"
            || stripped == "onsite"
        {
            continue;
        }
        if REGIONS_WITHOUT_COUNTRY.contains(&stripped.as_str()) {
            continue;
        }
        let is_upper_code = part.len() == 2 && part.chars().all(|c| c.is_ascii_uppercase());
        // "Austin, TX": a two-letter state code after a city means the United States.
        if is_upper_code && position > 0 {
            if let Some(country) = geo.states.get(&stripped) {
                parsed.country.get_or_insert_with(|| (*country).to_owned());
                continue;
            }
        }
        // "Atlanta, Georgia" is the US state, a standalone "Georgia" is the country.
        if stripped == "georgia" && position > 0 {
            parsed.country.get_or_insert_with(|| "US".to_owned());
            continue;
        }
        if let Some(country) = geo.countries.get(&stripped) {
            parsed.country.get_or_insert_with(|| (*country).to_owned());
            continue;
        }
        if is_upper_code && is_known_country(part) {
            parsed.country.get_or_insert_with(|| (*part).to_owned());
            continue;
        }
        if let Some(country) = geo.state_names.get(&stripped) {
            parsed.country.get_or_insert_with(|| (*country).to_owned());
            continue;
        }
        if let Some(country) = geo.cities.get(&stripped) {
            parsed.country.get_or_insert_with(|| (*country).to_owned());
            city_candidate.get_or_insert_with(|| title_case(part));
            continue;
        }
        if city_candidate.is_none()
            && part.chars().any(char::is_alphabetic)
            && part.chars().count() <= 40
            && !stripped.contains("remote")
            && !stripped.contains("office")
        {
            city_candidate = Some(title_case(part));
        }
    }
    parsed.city = city_candidate;
    parsed
}

fn title_case(value: &str) -> String {
    if value.chars().any(char::is_uppercase) {
        return value.trim().to_owned();
    }
    value
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::{country_from_name, parse_location};

    #[test]
    fn us_style_city_state_and_iso_codes_resolve() {
        let parsed = parse_location("San Francisco, CA");
        assert_eq!(parsed.country.as_deref(), Some("US"));
        assert_eq!(parsed.city.as_deref(), Some("San Francisco"));
        assert_eq!(parse_location("CA").country.as_deref(), Some("CA"));
        assert_eq!(
            parse_location("Toronto, ON, Canada").country.as_deref(),
            Some("CA")
        );
    }

    #[test]
    fn remote_markers_and_country_names_are_detected() {
        let parsed = parse_location("Remote - United Kingdom");
        assert!(parsed.remote);
        assert_eq!(parsed.country.as_deref(), Some("GB"));
        assert_eq!(parse_location("UK Only").country.as_deref(), Some("GB"));
        let worldwide = parse_location("Worldwide");
        assert!(worldwide.remote);
        assert_eq!(worldwide.country, None);
        assert_eq!(parse_location("Cologne").country.as_deref(), Some("DE"));
        assert_eq!(parse_location("Москва").country.as_deref(), Some("RU"));
    }

    #[test]
    fn country_lookup_accepts_names_and_codes() {
        assert_eq!(country_from_name("United States"), Some("US"));
        assert_eq!(country_from_name("de"), Some("DE"));
        assert_eq!(country_from_name("Narnia"), None);
    }
}
