//! Filtering, fuzzy search and sorting of plugin lists (shared by TUI and CLI).
//!
//! Query syntax: free text is fuzzy-matched against name and vendor;
//! `field:value` tokens filter by substring on one field. Fields: `name`,
//! `vendor`, `format`, `version`, `arch`, `status`, `path`, `scope`.
//! Example: `serum vendor:xfer format:vst3`.

use std::cmp::Ordering;

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config as MatcherConfig, Matcher, Utf32Str};

use crate::config::SortKey;
use crate::model::{Format, Plugin};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Query {
    pub fuzzy: String,
    pub fields: Vec<(String, String)>,
}

const FIELDS: [&str; 8] = [
    "name", "vendor", "format", "version", "arch", "status", "path", "scope",
];

impl Query {
    pub fn parse(s: &str) -> Query {
        let mut q = Query::default();
        let mut free = Vec::new();
        for tok in s.split_whitespace() {
            match tok.split_once(':') {
                Some((k, v)) if FIELDS.contains(&k.to_ascii_lowercase().as_str()) => {
                    q.fields.push((k.to_ascii_lowercase(), v.to_lowercase()));
                }
                _ => free.push(tok),
            }
        }
        q.fuzzy = free.join(" ");
        q
    }

    fn field_matches(p: &Plugin, key: &str, want: &str) -> bool {
        let hay = match key {
            "name" => p.name.clone(),
            "vendor" => p.vendor.clone().unwrap_or_default(),
            "format" => p.format.as_str().to_string(),
            "version" => p.version.clone().unwrap_or_default(),
            "arch" => format!(
                "{} {}",
                p.arch_label(),
                p.archs
                    .iter()
                    .map(|a| a.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
            "status" => p.status.label().to_string(),
            "path" => p.path.display().to_string(),
            "scope" => p.scope.to_string(),
            _ => return true,
        };
        hay.to_lowercase().contains(want)
    }
}

/// Indices into `plugins` that match, in display order.
///
/// With fuzzy text, results are ranked by match score (best first), ties
/// broken by the sort key; otherwise they are ordered by the sort key.
pub fn select(
    plugins: &[Plugin],
    query: &Query,
    format: Option<Format>,
    sort: SortKey,
    desc: bool,
) -> Vec<usize> {
    let mut matcher = Matcher::new(MatcherConfig::DEFAULT);
    let pattern = (!query.fuzzy.is_empty())
        .then(|| Pattern::parse(&query.fuzzy, CaseMatching::Ignore, Normalization::Smart));
    let mut buf = Vec::new();

    let mut hits: Vec<(usize, u32)> = plugins
        .iter()
        .enumerate()
        .filter(|(_, p)| format.is_none_or(|f| p.format == f))
        .filter(|(_, p)| {
            query
                .fields
                .iter()
                .all(|(k, v)| Query::field_matches(p, k, v))
        })
        .filter_map(|(i, p)| match &pattern {
            None => Some((i, 0)),
            Some(pat) => {
                let hay = format!("{} {}", p.name, p.vendor.as_deref().unwrap_or(""));
                pat.score(Utf32Str::new(&hay, &mut buf), &mut matcher)
                    .map(|s| (i, s))
            }
        })
        .collect();

    hits.sort_by(|(a, sa), (b, sb)| {
        let by_key = {
            let o = compare(&plugins[*a], &plugins[*b], sort);
            if desc { o.reverse() } else { o }
        };
        sb.cmp(sa).then(by_key)
    });
    hits.into_iter().map(|(i, _)| i).collect()
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

pub fn compare(a: &Plugin, b: &Plugin, key: SortKey) -> Ordering {
    let by_name = || lower(&a.name).cmp(&lower(&b.name));
    let o = match key {
        SortKey::Name => by_name(),
        SortKey::Vendor => {
            // Unknown vendors sort last.
            match (&a.vendor, &b.vendor) {
                (Some(x), Some(y)) => lower(x).cmp(&lower(y)),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            }
        }
        SortKey::Format => a.format.cmp(&b.format),
        SortKey::Version => natural_cmp(
            a.version.as_deref().unwrap_or(""),
            b.version.as_deref().unwrap_or(""),
        ),
        SortKey::Arch => a.arch_label().cmp(&b.arch_label()),
        SortKey::Status => a.status.label().cmp(b.status.label()),
        SortKey::Size => a.size.cmp(&b.size),
        SortKey::Path => a.path.cmp(&b.path),
    };
    o.then_with(by_name)
        .then_with(|| a.format.cmp(&b.format))
        .then_with(|| a.path.cmp(&b.path))
}

/// Compare strings treating digit runs as numbers ("1.10" > "1.9").
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(&c) = it.peek().filter(|c| c.is_ascii_digit()) {
                        s.push(c);
                        it.next();
                    }
                    s
                };
                let (n, m) = (take(&mut x), take(&mut y));
                let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
                let o = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_ascii_lowercase().cmp(&d.to_ascii_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Arch, Scope, Status};

    fn p(name: &str, vendor: Option<&str>, format: Format, version: &str) -> Plugin {
        Plugin {
            id: name.into(),
            name: name.into(),
            vendor: vendor.map(String::from),
            version: Some(version.into()),
            format,
            archs: vec![Arch::X86_64],
            platforms: vec![],
            path: format!("/p/{name}").into(),
            original_path: format!("/p/{name}").into(),
            status: Status::Active,
            scope: Scope::User,
            size: name.len() as u64,
            mtime: 0,
            hash: None,
            categories: vec![],
            uid: None,
            bridged: false,
            notes: vec![],
        }
    }

    fn names(ps: &[Plugin], idx: &[usize]) -> Vec<String> {
        idx.iter().map(|i| ps[*i].name.clone()).collect()
    }

    fn sample() -> Vec<Plugin> {
        vec![
            p("Serum", Some("Xfer"), Format::Vst3, "1.10"),
            p("Vital", Some("Vital Audio"), Format::Clap, "1.9"),
            p("diva", None, Format::Vst3, "1.4.7"),
        ]
    }

    #[test]
    fn sorts_by_key_and_direction() {
        let ps = sample();
        let q = Query::default();
        assert_eq!(
            names(&ps, &select(&ps, &q, None, SortKey::Name, false)),
            ["diva", "Serum", "Vital"]
        );
        assert_eq!(
            names(&ps, &select(&ps, &q, None, SortKey::Version, true)),
            ["Serum", "Vital", "diva"]
        );
        assert_eq!(
            names(&ps, &select(&ps, &q, None, SortKey::Vendor, false)),
            ["Vital", "Serum", "diva"]
        );
    }

    #[test]
    fn filters_by_format_and_fields() {
        let ps = sample();
        let q = Query::parse("format:vst3");
        assert_eq!(
            names(&ps, &select(&ps, &q, None, SortKey::Name, false)),
            ["diva", "Serum"]
        );
        let q = Query::parse("vendor:audio");
        assert_eq!(
            names(&ps, &select(&ps, &q, None, SortKey::Name, false)),
            ["Vital"]
        );
        assert_eq!(
            names(
                &ps,
                &select(
                    &ps,
                    &Query::default(),
                    Some(Format::Clap),
                    SortKey::Name,
                    false
                )
            ),
            ["Vital"]
        );
    }

    #[test]
    fn fuzzy_matches_name_and_vendor() {
        let ps = sample();
        let q = Query::parse("srm");
        assert_eq!(
            names(&ps, &select(&ps, &q, None, SortKey::Name, false)),
            ["Serum"]
        );
        let q = Query::parse("xfer");
        assert_eq!(
            names(&ps, &select(&ps, &q, None, SortKey::Name, false)),
            ["Serum"]
        );
        assert!(select(&ps, &Query::parse("zzzz"), None, SortKey::Name, false).is_empty());
    }

    #[test]
    fn query_parsing() {
        let q = Query::parse("foo arch:ARM64 bar http://x");
        assert_eq!(q.fuzzy, "foo bar http://x");
        assert_eq!(q.fields, vec![("arch".into(), "arm64".into())]);
    }

    #[test]
    fn natural_order() {
        assert_eq!(natural_cmp("1.10", "1.9"), Ordering::Greater);
        assert_eq!(natural_cmp("v2", "v10"), Ordering::Less);
        assert_eq!(natural_cmp("1.0", "1.0"), Ordering::Equal);
        assert_eq!(natural_cmp("", "1"), Ordering::Less);
        assert_eq!(natural_cmp("007", "7"), Ordering::Equal);
    }
}
