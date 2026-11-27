//! English and German. Each text is written where it is used, as `l.t("English", "Deutsch")`.

use crate::config::Lang;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct L {
    pub de: bool,
}

impl L {
    pub fn new(lang: Lang) -> L {
        let de = match lang {
            Lang::De => true,
            Lang::En => false,
            Lang::Auto => false,
        };
        L { de }
    }

    pub fn t(self, en: &'static str, de: &'static str) -> &'static str {
        if self.de { de } else { en }
    }

    /// Groups the whole part of a decimal coin amount: `1,234.5` in English, `1.234,5` in German.
    pub fn amount(self, units: u64) -> String {
        let text = neb_wallet::format_amount(units);
        let (whole, frac) = text.split_once('.').map_or((text.as_str(), ""), |(a, b)| (a, b));
        let sep = if self.de { '.' } else { ',' };
        let mut grouped = String::new();
        for (i, c) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i).is_multiple_of(3) {
                grouped.push(sep);
            }
            grouped.push(c);
        }
        if frac.is_empty() { grouped } else { format!("{grouped}{}{frac}", if self.de { ',' } else { '.' }) }
    }

    /// A signed amount with a plus or minus sign.
    pub fn delta(self, units: i64) -> String {
        let sign = if units < 0 { "−" } else { "+" };
        format!("{sign}{}", self.amount(units.unsigned_abs()))
    }

    pub fn int(self, n: u64) -> String {
        let s = n.to_string();
        let sep = if self.de { '.' } else { ',' };
        let mut out = String::new();
        for (i, c) in s.chars().enumerate() {
            if i > 0 && (s.len() - i).is_multiple_of(3) {
                out.push(sep);
            }
            out.push(c);
        }
        out
    }

    /// "5 min ago" / "vor 5 min" for recent times, a UTC date for older ones.
    pub fn ago(self, unix: u64, now: u64) -> String {
        let d = now.saturating_sub(unix);
        let (n, unit_en, unit_de) = match d {
            0..60 => return self.t("just now", "gerade eben").into(),
            60..3600 => (d / 60, "min", "min"),
            3600..86_400 => (d / 3600, "h", "h"),
            _ => return utc_date(unix),
        };
        if self.de { format!("vor {n} {unit_de}") } else { format!("{n} {unit_en} ago") }
    }
}

/// `2026-01-01 12:00 UTC`.
pub fn utc_date(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    // civil from days (H. Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02} UTC", secs / 3600, secs % 3600 / 60)
}

/// Parses an amount typed by the user: `1.5`, `1,5`, `0.00000522`. Thousands separators are not accepted, so that
/// `1,500` cannot be read as one and a half thousand by mistake.
pub fn parse_amount(text: &str) -> Result<u64, &'static str> {
    let t = text.trim().replace(' ', "");
    if t.matches([',', '.']).count() > 1 {
        return Err("use one decimal point and no thousands separators");
    }
    // "1,500" or "1.500" could mean one and a half or fifteen hundred: refuse rather than guess
    if let Some((whole, frac)) = t.split_once([',', '.'])
        && frac.len() == 3
        && !whole.is_empty()
        && whole.trim_start_matches('0') != ""
    {
        return Err("ambiguous with three decimals: write 1500 for fifteen hundred, or 1.5 / 1.5000 for one and a half");
    }
    neb_wallet::parse_amount(&t.replace(',', ".")).map_err(|e| match e {
        neb_wallet::AmountError::Empty => "enter an amount",
        neb_wallet::AmountError::BadCharacter => "the amount may only hold digits and one decimal point",
        neb_wallet::AmountError::TooManyDecimals => "at most 8 decimals",
        neb_wallet::AmountError::Overflow => "the amount is too large",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_and_dates() {
        let en = L { de: false };
        let de = L { de: true };
        assert_eq!(en.amount(123_456_789_000_000), "1,234,567.89");
        assert_eq!(de.amount(123_456_789_000_000), "1.234.567,89");
        assert_eq!(en.amount(522), "0.00000522");
        assert_eq!(en.delta(-150_000_000), "−1.5");
        assert_eq!(parse_amount("1,5"), Ok(150_000_000));
        assert_eq!(parse_amount(" 0.00000522 "), Ok(522));
        assert!(parse_amount("1,500.5").is_err());
        assert!(parse_amount("1,500").is_err());
        assert!(parse_amount("2.500").is_err());
        assert_eq!(parse_amount("0.500"), Ok(50_000_000));
        assert_eq!(parse_amount("1.5000"), Ok(150_000_000));
        assert!(parse_amount("1e5").is_err());
        assert_eq!(utc_date(1_795_000_000), "2026-11-18 11:06 UTC");
    }
}
