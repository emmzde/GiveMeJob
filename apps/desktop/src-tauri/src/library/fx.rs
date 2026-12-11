//! Currency conversion for salary normalisation. Reference rates match the ones the
//! catalog exporter used for the seed snapshot; the sync engine refreshes them from
//! the European Central Bank feed published by Frankfurter when it is reachable.

use std::collections::HashMap;

use rusqlite::{params, Connection};

pub(crate) const REFERENCE_AS_OF: &str = "2026-07-31";
pub(crate) const REFERENCE_PROVIDER: &str = "seed-reference";

/// US dollars per one unit of currency.
const REFERENCE_RATES: &[(&str, f64)] = &[
    ("USD", 1.0),
    ("EUR", 1.139_17),
    ("GBP", 1.330_18),
    ("CAD", 0.709_27),
    ("AUD", 0.695_89),
    ("NZD", 0.577_97),
    ("CHF", 1.221_28),
    ("SEK", 0.102_95),
    ("DKK", 0.152_26),
    ("NOK", 0.098_00),
    ("PLN", 0.262_94),
    ("CZK", 0.047_03),
    ("HUF", 0.003_15),
    ("RON", 0.224_00),
    ("BGN", 0.582_00),
    ("TRY", 0.021_11),
    ("ILS", 0.326_86),
    ("INR", 0.010_44),
    ("JPY", 0.006_10),
    ("KRW", 0.000_72),
    ("CNY", 0.139_00),
    ("HKD", 0.127_40),
    ("TWD", 0.030_88),
    ("SGD", 0.773_69),
    ("MYR", 0.235_00),
    ("THB", 0.029_80),
    ("IDR", 0.000_061),
    ("PHP", 0.016_26),
    ("ZAR", 0.059_76),
    ("BRL", 0.195_42),
    ("MXN", 0.057_26),
];

const PERIOD_FACTORS: &[(&str, f64)] = &[
    ("year", 1.0),
    ("month", 12.0),
    ("week", 52.0),
    ("day", 260.0),
    ("hour", 2080.0),
];

pub(crate) fn seed_reference_rates(connection: &Connection) -> rusqlite::Result<()> {
    for (currency, rate) in REFERENCE_RATES {
        connection.execute(
            "INSERT OR IGNORE INTO fx_rates(currency, usd_per_unit, as_of, provider) VALUES (?1, ?2, ?3, ?4)",
            params![currency, rate, REFERENCE_AS_OF, REFERENCE_PROVIDER],
        )?;
    }
    Ok(())
}

/// Stores rates expressed as "units of currency per one US dollar".
pub(crate) fn store_rates_per_usd(
    connection: &Connection,
    per_usd: &HashMap<String, f64>,
    as_of: &str,
    provider: &str,
) -> rusqlite::Result<usize> {
    let mut stored = 0;
    for (currency, units) in per_usd {
        if currency.len() != 3 || !currency.bytes().all(|byte| byte.is_ascii_uppercase()) {
            continue;
        }
        if !units.is_finite() || *units <= 0.0 {
            continue;
        }
        connection.execute(
            "INSERT INTO fx_rates(currency, usd_per_unit, as_of, provider) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(currency) DO UPDATE SET usd_per_unit = excluded.usd_per_unit,
               as_of = excluded.as_of, provider = excluded.provider",
            params![currency, 1.0 / units, as_of, provider],
        )?;
        stored += 1;
    }
    Ok(stored)
}

#[derive(Debug, Clone, Default)]
pub(crate) struct FxTable {
    rates: HashMap<String, f64>,
}

impl FxTable {
    pub(crate) fn load(connection: &Connection) -> Self {
        let mut rates = REFERENCE_RATES
            .iter()
            .map(|(currency, rate)| ((*currency).to_owned(), *rate))
            .collect::<HashMap<_, _>>();
        if let Ok(mut statement) = connection.prepare("SELECT currency, usd_per_unit FROM fx_rates")
        {
            if let Ok(rows) = statement.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, f64>(1)?))
            }) {
                for (currency, rate) in rows.flatten() {
                    rates.insert(currency, rate);
                }
            }
        }
        Self { rates }
    }

    #[cfg(test)]
    pub(crate) fn reference() -> Self {
        Self {
            rates: REFERENCE_RATES
                .iter()
                .map(|(currency, rate)| ((*currency).to_owned(), *rate))
                .collect(),
        }
    }

    pub(crate) fn usd_per_unit(&self, currency: &str) -> Option<f64> {
        self.rates.get(&currency.to_ascii_uppercase()).copied()
    }

    /// Annualised salary midpoint in US dollars, or `None` when the currency or
    /// period is unknown or the result is implausible.
    pub(crate) fn annual_usd(
        &self,
        min: Option<f64>,
        max: Option<f64>,
        currency: Option<&str>,
        period: Option<&str>,
    ) -> Option<f64> {
        let low = min.filter(|value| value.is_finite() && *value > 0.0);
        let high = max.filter(|value| value.is_finite() && *value > 0.0);
        let midpoint = match (low, high) {
            (Some(low), Some(high)) => (low + high) / 2.0,
            (Some(value), None) | (None, Some(value)) => value,
            (None, None) => return None,
        };
        let rate = self.usd_per_unit(currency?)?;
        let factor = PERIOD_FACTORS
            .iter()
            .find(|(name, _)| Some(*name) == period.or(Some("year")))
            .map(|(_, factor)| *factor)?;
        let annual = midpoint * factor * rate;
        (1_000.0..=5_000_000.0)
            .contains(&annual)
            .then_some(annual.round())
    }
}

#[cfg(test)]
mod tests {
    use super::FxTable;

    #[test]
    fn annualises_with_the_seed_formula() {
        let fx = FxTable::reference();
        assert_eq!(
            fx.annual_usd(Some(26.0), Some(31.0), Some("USD"), Some("hour")),
            Some(59_280.0)
        );
        assert_eq!(
            fx.annual_usd(Some(5000.0), None, Some("EUR"), Some("month")),
            Some(68_350.0)
        );
        assert_eq!(
            fx.annual_usd(Some(100.0), None, Some("XXX"), Some("year")),
            None
        );
        assert_eq!(
            fx.annual_usd(Some(5.0), None, Some("USD"), Some("year")),
            None
        );
    }
}
