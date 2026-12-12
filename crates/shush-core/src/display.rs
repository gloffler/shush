//! Human-readable formatting helpers shared by the TUI and CLI.

pub fn size(bytes: u64) -> String {
    humansize::format_size(bytes, humansize::DECIMAL)
}

/// `YYYY-MM-DD` (UTC) from seconds since the Unix epoch.
pub fn date(secs: u64) -> String {
    if secs == 0 {
        return "-".into();
    }
    // Howard Hinnant's civil_from_days.
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Clean up vendor-supplied version strings: keep the leading dotted version
/// and an attached suffix ("1.2.0-beta3"), dropping wrappers and trailing text
/// such as `['2.03.0[4196]']` or `5.4.3 Authorization: X`.
/// Returns None when the string has no dotted version (it is then kept as is).
pub fn normalize_version(raw: &str) -> Option<String> {
    let chars: Vec<char> = raw.chars().collect();
    let start = chars.iter().position(|c| c.is_ascii_digit())?;
    let mut end = start;
    while end < chars.len() && (chars[end].is_ascii_digit() || chars[end] == '.') {
        end += 1;
    }
    let core: String = chars[start..end].iter().collect();
    let core = core.trim_end_matches('.');
    if !core.contains('.') {
        return None;
    }
    let mut out = core.to_string();
    // Keep a suffix glued on with '-' or a letter (1.0b3, 2.1-rc1), not brackets or spaces.
    let mut i = start + core.chars().count();
    if i < chars.len() && (chars[i] == '-' || chars[i].is_ascii_alphabetic()) {
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '-') {
            out.push(chars[i]);
            i += 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        let n = |s| normalize_version(s);
        assert_eq!(n("1.4.2").as_deref(), Some("1.4.2"));
        assert_eq!(n("['2.03.0[4196]']").as_deref(), Some("2.03.0"));
        assert_eq!(
            n("5.4.3.17500 Authorization: MicroShift").as_deref(),
            Some("5.4.3.17500")
        );
        assert_eq!(n("1.0b3").as_deref(), Some("1.0b3"));
        assert_eq!(n("2.1-rc1 (build 7)").as_deref(), Some("2.1-rc1"));
        assert_eq!(n("v3.2").as_deref(), Some("3.2"));
        assert_eq!(n("7"), None);
        assert_eq!(n("beta"), None);
        assert_eq!(n(""), None);
    }

    #[test]
    fn dates() {
        assert_eq!(date(0), "-");
        assert_eq!(date(86_400), "1970-01-02");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(date(1_765_411_200), "2025-12-11");
    }

    #[test]
    fn sizes() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(1500), "1.50 kB");
    }
}
