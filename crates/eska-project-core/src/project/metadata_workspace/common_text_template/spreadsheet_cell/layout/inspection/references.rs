//! Lazy, bounded BSL lookup for one named object. Never runs on layout opening.
use super::{
    Layout, ObjectError, ObjectId, ProjectSession, SpreadsheetInspectionQuery, invalid_query,
};
use crate::project::{
    metadata_edit::snapshot_bytes,
    metadata_rename::{
        bsl::{
            is_identifier,
            layout_references::{LayoutReferenceKind, layout_references},
        },
        same_name,
    },
};
use memchr::memmem::Finder;
use serde_json::{Value, json};
use std::{fs, io::Read};
use std::{
    path::Path,
    time::{Duration, Instant},
};

const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SCAN_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_MODULES: usize = 25_000;
const MAX_RESULTS: usize = 10_000;
const MAX_SCAN_TIME: Duration = Duration::from_secs(12);

fn named(layout: &Layout, kind: &str, name: &str) -> bool {
    match kind {
        "area" => layout.areas.iter().any(|area| same_name(&area.name, name)),
        "drawing" => layout
            .drawings
            .iter()
            .any(|d| d.names.iter().any(|n| same_name(n, name))),
        "parameter" | "detail" => {
            let detail = kind == "detail";
            layout.rows.iter().flat_map(|r| &r.cells).any(|cell| {
                let value = if detail {
                    &cell.detail_parameter
                } else {
                    &cell.parameter
                };
                value.as_ref().is_some_and(|n| same_name(n, name))
                    || !detail
                        && cell
                            .format
                            .and_then(|i| i.checked_sub(1))
                            .and_then(|i| layout.formats.get(i as usize))
                            .is_some_and(|f| f.fill_type.as_deref() == Some("Template"))
                        && cell.texts.values().any(|text| {
                            text.split('[')
                                .skip(1)
                                .filter_map(|part| part.split_once(']').map(|(n, _)| n))
                                .any(|n| same_name(n, name))
                        })
            }) || layout.drawings.iter().any(|d| {
                let value = if detail {
                    &d.detail_parameter
                } else {
                    &d.parameter
                };
                value.as_ref().is_some_and(|n| same_name(n, name))
            })
        }
        _ => false,
    }
}

// The common Russian/ASCII identifier path uses reusable SIMD substring
// finders, including mixed-case spelling. For other Unicode identifiers fall
// back to the exact same comparison as the BSL lexer.
fn same_character(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase()) || a.to_uppercase().eq(b.to_uppercase())
}
// For these anchors simple lower/upper spellings exhaust the Unicode
// equivalence used by same_character. Other identifiers take the exact slow
// path. Prefix/suffix comparisons walk Unicode characters, not byte lengths.
fn safe_anchor(c: char) -> bool {
    c.is_ascii_digit()
        || c == '_'
        || c.is_ascii_alphabetic() && !matches!(c.to_ascii_lowercase(), 'i' | 'k' | 's')
        || "АаБбГгЕеЁёЖжЗзИиЙйКкЛлМмНнПпРрУуФфХхЦцЧчШшЩщЬьЭэЮюЯя".contains(c)
}
struct Anchor<'a> {
    prefix: &'a str,
    suffix: &'a str,
    lower: Finder<'static>,
    upper: Option<Finder<'static>>,
    width: usize,
}
impl Anchor<'_> {
    fn contains(&self, input: &str) -> bool {
        let matches = |finder: &Finder<'_>| {
            finder.find_iter(input.as_bytes()).any(|position| {
                let Some(before) = input.get(..position) else {
                    return false;
                };
                let Some(after) = input.get(position + self.width..) else {
                    return false;
                };
                let mut before = before.chars().rev();
                let mut after = after.chars();
                self.prefix.chars().rev().all(|expected| {
                    before
                        .next()
                        .is_some_and(|actual| same_character(actual, expected))
                }) && self.suffix.chars().all(|expected| {
                    after
                        .next()
                        .is_some_and(|actual| same_character(actual, expected))
                })
            })
        };
        matches(&self.lower) || self.upper.as_ref().is_some_and(matches)
    }
}
struct Matcher<'a> {
    name: &'a str,
    exact: Finder<'a>,
    anchor: Option<Anchor<'a>>,
}
impl<'a> Matcher<'a> {
    fn new(name: &'a str) -> Self {
        let anchor = name
            .char_indices()
            .find(|(_, c)| c.is_ascii_digit())
            .or_else(|| {
                name.char_indices()
                    .find(|(_, c)| c.is_ascii() && safe_anchor(*c))
            })
            .or_else(|| name.char_indices().find(|(_, c)| safe_anchor(*c)))
            .map(|(offset, c)| {
                let lower = c.to_lowercase().to_string();
                let upper = c.to_uppercase().to_string();
                Anchor {
                    prefix: &name[..offset],
                    suffix: &name[offset + c.len_utf8()..],
                    lower: Finder::new(lower.as_bytes()).into_owned(),
                    upper: (lower != upper).then(|| Finder::new(upper.as_bytes()).into_owned()),
                    width: c.len_utf8(),
                }
            });
        Self {
            name,
            exact: Finder::new(name.as_bytes()),
            anchor,
        }
    }
    fn contains(&self, input: &str) -> bool {
        self.exact.find(input.as_bytes()).is_some()
            || self.anchor.as_ref().map_or_else(
                || {
                    input
                        .split(|c: char| !(c == '_' || c.is_alphanumeric()))
                        .any(|word| same_name(word, self.name))
                },
                |anchor| anchor.contains(input),
            )
    }
}

struct Scan {
    offset: usize,
    limit: usize,
    total: usize,
    items: Vec<Value>,
    modules: usize,
    skipped: usize,
    scanned_bytes: u64,
    // Account for actual IO even for files that cannot be lexed.
    read_bytes: u64,
    bounded: bool,
    buffer: Vec<u8>,
}
impl Scan {
    fn new(offset: usize, limit: usize) -> Self {
        Self {
            offset,
            limit,
            total: 0,
            items: Vec::with_capacity(limit),
            modules: 0,
            skipped: 0,
            scanned_bytes: 0,
            read_bytes: 0,
            bounded: false,
            buffer: Vec::new(),
        }
    }
    fn file(
        &mut self,
        root: &Path,
        path: &Path,
        template: Option<&str>,
        template_matcher: &Matcher<'_>,
        kind: LayoutReferenceKind,
        name_matcher: &Matcher<'_>,
    ) {
        let full = root.join(path);
        let Ok(metadata) = full.symlink_metadata() else {
            self.skipped += 1;
            return;
        };
        if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
            self.skipped += 1;
            return;
        }
        let remaining = MAX_SCAN_BYTES.saturating_sub(self.read_bytes);
        if metadata.len() > remaining {
            self.bounded = true;
            return;
        }
        self.buffer.clear();
        // Metadata can be stale if a module grows while it is being read.
        // One extra byte detects truncation instead of lexing a partial module.
        let read = fs::File::open(&full).and_then(|file| {
            file.take(MAX_FILE_BYTES.min(remaining) + 1)
                .read_to_end(&mut self.buffer)
        });
        let actual = self.buffer.len() as u64;
        self.read_bytes += actual;
        if actual > remaining {
            self.bounded = true;
            return;
        }
        if read.is_err() || actual > MAX_FILE_BYTES {
            self.skipped += 1;
            return;
        }
        let Ok(input) = std::str::from_utf8(&self.buffer) else {
            self.skipped += 1;
            return;
        };
        self.modules += 1;
        self.scanned_bytes += input.len() as u64;
        // Do not present thousands of unrelated generic "Шапка"/"Сумма"
        // accesses. Only modules that lexically mention the requested template
        // can contribute unresolved candidates; dynamic cross-module use remains unknown.
        if !template_matcher.contains(input) || !name_matcher.contains(input) {
            return;
        }
        let Some((references, truncated)) = layout_references(
            input,
            template,
            kind,
            name_matcher.name,
            MAX_RESULTS - self.total,
        ) else {
            self.skipped += 1;
            return;
        };
        let mut digest = None;
        for hit in references {
            if (self.offset..self.offset + self.limit).contains(&self.total) {
                let digest = digest.get_or_insert_with(|| snapshot_bytes(input.as_bytes()));
                let mut value = json!(hit);
                value["relativePath"] = json!(path);
                value["sourceSnapshot"] = json!(digest);
                self.items.push(value);
            }
            self.total += 1;
        }
        self.bounded |= truncated;
    }
    fn limit_reached(&self, start: Instant) -> bool {
        self.modules + self.skipped >= MAX_MODULES
            || start.elapsed() >= MAX_SCAN_TIME
            || self.total >= MAX_RESULTS
            || self.read_bytes >= MAX_SCAN_BYTES
    }
    fn walk(
        &mut self,
        root: &Path,
        exclusions: &[std::path::PathBuf],
        template: Option<&str>,
        template_matcher: &Matcher<'_>,
        lexical: LayoutReferenceKind,
        name_matcher: &Matcher<'_>,
    ) {
        let start = Instant::now();
        // Stream a deterministic directory traversal instead of collecting every
        // XML path in the configuration. Bound time even during enumeration.
        let mut pending = vec![std::path::PathBuf::new()];
        while let Some(dir) = pending.pop() {
            if self.limit_reached(start) {
                self.bounded = true;
                break;
            }
            let Ok(entries) = fs::read_dir(root.join(&dir)) else {
                self.skipped += 1;
                continue;
            };
            let Ok(mut entries) = entries.collect::<Result<Vec<_>, _>>() else {
                self.skipped += 1;
                continue;
            };
            entries.sort_by_cached_key(std::fs::DirEntry::file_name);
            let mut directories = Vec::new();
            for entry in entries {
                if self.limit_reached(start) {
                    self.bounded = true;
                    break;
                }
                let path = dir.join(entry.file_name());
                if exclusions.iter().any(|excluded| path.starts_with(excluded)) {
                    continue;
                }
                let Ok(kind) = entry.file_type() else {
                    self.skipped += 1;
                    continue;
                };
                if kind.is_dir() {
                    directories.push(path);
                    continue;
                }
                if kind.is_symlink() {
                    self.skipped += 1;
                    continue;
                }
                let Some(file) = path.file_name().and_then(|n| n.to_str()) else {
                    self.skipped += 1;
                    continue;
                };
                if file
                    .as_bytes()
                    .get(file.len().saturating_sub(10)..)
                    .is_some_and(|suffix| suffix.eq_ignore_ascii_case(b"module.bin"))
                {
                    self.skipped += 1;
                    continue;
                }
                if kind.is_file()
                    && path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("bsl"))
                {
                    self.file(
                        root,
                        &path,
                        template,
                        template_matcher,
                        lexical,
                        name_matcher,
                    );
                    if self.bounded {
                        break;
                    }
                }
            }
            if self.bounded {
                break;
            }
            pending.extend(directories.into_iter().rev());
        }
    }
    fn finish(self, kind: &str, name: &str) -> Value {
        let next = (self.offset + self.items.len() < self.total && !self.items.is_empty())
            .then_some(self.offset + self.items.len());
        json!({"kind":kind,"name":name,"offset":self.offset,"nextOffset":next,"total":self.total,
            "items":self.items,"formats":[],"scanComplete":!self.bounded && self.skipped==0,
            "dynamicReferencesUnknown":true,"scanScope":"modulesMentioningTemplate","scannedModules":self.modules,"skippedModules":self.skipped,
            "scanBounded":self.bounded,"scannedBytes":self.scanned_bytes})
    }
}

pub(super) fn read(
    project: &ProjectSession,
    id: &ObjectId,
    layout: &Layout,
    request: &SpreadsheetInspectionQuery,
) -> Result<Value, ObjectError> {
    let (kind, name) = request
        .query
        .as_deref()
        .and_then(|q| q.split_once(':'))
        .ok_or_else(invalid_query)?;
    if !is_identifier(name) || !named(layout, kind, name) {
        return Err(invalid_query());
    }
    let lexical = match kind {
        "area" => LayoutReferenceKind::Area,
        "parameter" | "detail" => LayoutReferenceKind::Parameter,
        "drawing" => LayoutReferenceKind::Drawing,
        _ => return Err(invalid_query()),
    };
    let name_matcher = Matcher::new(name);
    let object = project.object(id).map_err(|_| invalid_query())?;
    let template_matcher = Matcher::new(&object.name);
    let template = if id.as_str().starts_with("common-template:") && id.parent().is_none() {
        Some(object.name.as_str())
    } else {
        None
    };
    let root = project.project().source();
    let mut scan = Scan::new(
        request.offset.unwrap_or(0),
        request.limit.unwrap_or(super::DEFAULT_LIMIT),
    );
    scan.walk(
        root,
        &project.rename_exclusions(),
        template,
        &template_matcher,
        lexical,
        &name_matcher,
    );
    Ok(scan.finish(kind, name))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matcher_preserves_case_variants_in_unicode() {
        for (name, actual) in [
            ("ПФ_MXL_КО1", "пФ_mxL_ко1"),
            ("Шапка", "шАПКА"),
            ("K", "\u{212a}"),
            ("I", "ı"),
            ("В1", "ᲀ1"),
            ("яК1", "Я\u{212a}1"),
        ] {
            assert_eq!(
                Matcher::new(name).contains(actual),
                same_name(name, actual),
                "{name} {actual}"
            );
        }
        assert!(!Matcher::new("Шапка").contains("НеШафка"));
    }
    #[test]
    fn unreadable_modules_also_consume_the_io_budget() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("bad.bsl"), [0xff, 0xfe]).unwrap();
        fs::write(root.path().join("next.bsl"), b"abc").unwrap();
        let mut scan = Scan::new(0, 8);
        scan.read_bytes = MAX_SCAN_BYTES - 4;
        let template = Matcher::new("Template");
        let name = Matcher::new("Header");
        let kind = LayoutReferenceKind::Area;
        scan.file(
            root.path(),
            Path::new("bad.bsl"),
            None,
            &template,
            kind,
            &name,
        );
        assert_eq!(scan.read_bytes, MAX_SCAN_BYTES - 2);
        assert_eq!(scan.scanned_bytes, 0);
        assert_eq!(scan.skipped, 1);
        scan.file(
            root.path(),
            Path::new("next.bsl"),
            None,
            &template,
            kind,
            &name,
        );
        assert!(scan.bounded);
        assert_eq!(scan.modules, 0);
        assert_eq!(scan.read_bytes, MAX_SCAN_BYTES - 2);
    }

    #[test]
    fn fast_anchors_cover_every_case_equivalent() {
        let safe: Vec<_> = (0..=0x7f)
            .filter_map(char::from_u32)
            .chain('А'..='я')
            .chain(['Ё', 'ё'])
            .filter(|&c| safe_anchor(c))
            .collect();
        for ch in (0..=0x0010_ffff).filter_map(char::from_u32) {
            if !ch.is_alphabetic() {
                continue;
            }
            for &anchor in &safe {
                if same_character(ch, anchor) {
                    assert!(
                        ch.to_string() == anchor.to_lowercase().to_string()
                            || ch.to_string() == anchor.to_uppercase().to_string(),
                        "{ch} {anchor}"
                    );
                }
            }
        }
    }
}
