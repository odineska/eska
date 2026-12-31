//! Atomic, literal search and replacement of existing localized plain-text cells.
//! No parameter/template renaming, no XML rewrite and no repeated scalar plans.
use super::structure::{StructurePlan, apply_byte_edits};
use super::{
    CORE, EditError, MAX_MERGE_CHECKS, Merge, Node, ObjectError, ObjectId, PathBuf, PlainFormats,
    ProjectSession, SPREADSHEET, TEXT_LIMIT, children, column_scope, escape, indexed, invalid,
    merge_anchor, merge_bounds, portable_language, required, spreadsheet_xml, text_content,
    translations, unique, unsupported,
};
use memchr::memmem::Finder;
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, ops::Range};

const MAX_CHANGES: usize = 512;
const MAX_PREVIEW_BYTES: usize = 256 * 1024;
const MAX_QUERY_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReplaceRange {
    pub row: u32,
    pub column: u32,
    pub end_row: u32,
    pub end_column: u32,
}
impl ReplaceRange {
    const fn valid(self) -> bool {
        self.row <= self.end_row
            && self.column <= self.end_column
            && self.end_row < 100_000
            && self.end_column < 4096
    }
    const fn contains(self, row: u32, column: u32) -> bool {
        row >= self.row && row <= self.end_row && column >= self.column && column <= self.end_column
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReplaceTextRequest {
    pub query: String,
    pub replacement: String,
    pub language: String,
    pub case_sensitive: bool,
    #[serde(default)]
    pub whole_cell: bool,
    pub range: Option<ReplaceRange>,
}
impl ReplaceTextRequest {
    fn validate(&self) -> Result<(), ObjectError> {
        if self.query.is_empty()
            || self.query.len() > MAX_QUERY_BYTES
            || !portable_language(&self.language)
            || self.range.is_some_and(|range| !range.valid())
        {
            return Err(invalid("replacement", "invalid_spreadsheet_replace"));
        }
        escape(&self.query)?;
        escape(&self.replacement)?;
        Ok(())
    }
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplacedCell {
    pub row: u32,
    pub column: u32,
    pub before: String,
    pub after: String,
    pub occurrences: usize,
}
#[derive(Default, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceTextReceipt {
    pub matched_cells: usize,
    pub occurrences: usize,
    pub skipped_cells: usize,
    pub skipped_occurrences: usize,
    pub unchanged_cells: usize,
    /// Oversized localized records are excluded, not assumed not to match.
    pub unexamined_cells: usize,
    pub cells: Vec<ReplacedCell>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpreadsheetReplaceTextEdit {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub paths: Vec<PathBuf>,
    #[serde(flatten)]
    pub receipt: ReplaceTextReceipt,
}

struct Matcher<'a> {
    finder: Finder<'a>,
    case_sensitive: bool,
    whole_cell: bool,
    folded: String,
    boundaries: Vec<(usize, usize)>,
    ranges: Vec<Range<usize>>,
}
impl<'a> Matcher<'a> {
    fn new(query: &'a str, request: &ReplaceTextRequest) -> Self {
        Self {
            finder: Finder::new(query.as_bytes()),
            case_sensitive: request.case_sensitive,
            whole_cell: request.whole_cell,
            folded: String::new(),
            boundaries: Vec::new(),
            ranges: Vec::new(),
        }
    }
    fn ranges(&mut self, text: &str) -> &[Range<usize>] {
        self.ranges.clear();
        let len = self.finder.needle().len();
        if self.case_sensitive {
            if self.whole_cell {
                if text.as_bytes() == self.finder.needle() {
                    self.ranges.push(0..text.len());
                }
            } else {
                self.ranges.extend(
                    self.finder
                        .find_iter(text.as_bytes())
                        .map(|start| start..start + len),
                );
            }
            return &self.ranges;
        }
        // Map lowercased UTF-8 boundaries back to complete original code points.
        // This never matches only part of a Unicode lowercase expansion.
        self.folded.clear();
        self.boundaries.clear();
        for (i, ch) in text.char_indices() {
            self.boundaries.push((self.folded.len(), i));
            self.folded.extend(ch.to_lowercase());
        }
        self.boundaries.push((self.folded.len(), text.len()));
        if self.whole_cell {
            if self.folded.as_bytes() == self.finder.needle() {
                self.ranges.push(0..text.len());
            }
            return &self.ranges;
        }
        let mut offset = 0;
        while let Some(found) = self.finder.find(&self.folded.as_bytes()[offset..]) {
            let start = offset + found;
            let end = start + len;
            let bound = |point| {
                self.boundaries
                    .binary_search_by_key(&point, |&(folded, _)| folded)
                    .ok()
                    .map(|i| self.boundaries[i].1)
            };
            if let (Some(a), Some(b)) = (bound(start), bound(end)) {
                self.ranges.push(a..b);
                offset = end;
            } else {
                offset = start + 1;
            }
        }
        &self.ranges
    }
}
fn replacement(text: &str, ranges: &[Range<usize>], new: &str) -> Result<String, ObjectError> {
    let removed = ranges.iter().map(Range::len).sum::<usize>();
    let len = text.len() - removed + ranges.len().saturating_mul(new.len());
    if len > TEXT_LIMIT {
        return Err(invalid("replacement", "too_large"));
    }
    let mut result = String::with_capacity(len);
    let mut cursor = 0;
    for range in ranges {
        result.push_str(&text[cursor..range.start]);
        result.push_str(new);
        cursor = range.end;
    }
    result.push_str(&text[cursor..]);
    Ok(result)
}

fn localized<'a, 'input>(
    cell: Node<'a, 'input>,
    language: &str,
) -> Result<Option<Node<'a, 'input>>, ObjectError> {
    let Some(tl) = unique(cell, SPREADSHEET, "tl")? else {
        return Ok(None);
    };
    let mut result = None;
    for item in children(tl, CORE, "item") {
        let lang = required(item, CORE, "lang")?;
        if lang.text() == Some(language)
            && result.replace(required(item, CORE, "content")?).is_some()
        {
            return Err(unsupported());
        }
    }
    Ok(result)
}
fn display_content<'a>(content: Node<'a, '_>) -> Option<Cow<'a, str>> {
    let mut segments = content.children().filter_map(|n| n.text());
    let first = segments.next().unwrap_or("");
    if first.len() > TEXT_LIMIT {
        return None;
    }
    let Some(second) = segments.next() else {
        return Some(Cow::Borrowed(first));
    };
    let mut text = String::from(first);
    for segment in std::iter::once(second).chain(segments) {
        if text.len() + segment.len() > TEXT_LIMIT {
            return None;
        }
        text.push_str(segment);
    }
    Some(Cow::Owned(text))
}

fn bounds(
    root: Node<'_, '_>,
    formats: &PlainFormats,
) -> Result<(Vec<Merge>, Vec<Merge>), ObjectError> {
    let (mut plain, mut scoped) = (Vec::new(), Vec::new());
    for entry in children(root, SPREADSHEET, "merge") {
        let merge = merge_bounds(entry)?;
        if let Some(id) = column_scope(entry, "columnsID")? {
            if !formats.named.contains_key(&id) {
                return Err(unsupported());
            }
            // Do not infer which scoped merge anchor is editable. Exclude all
            // its coordinates; ordinary cells outside it can still be reviewed.
            scoped.push(merge);
        } else {
            plain.push(merge);
        }
    }
    Ok((plain, scoped))
}
// Map decoded text offsets onto the exact XML spelling. Only replaced spans
// change: untouched entities, CRLF/LF, punctuation and whitespace stay intact.
fn xml_scalar(raw: &str) -> Option<(char, usize)> {
    if let Some(entity) = raw.strip_prefix('&') {
        let end = entity.find(';')?;
        let name = &entity[..end];
        let value = match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let number = if let Some(hex) = name.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16).ok()?
                } else {
                    name.strip_prefix('#')?.parse().ok()?
                };
                char::from_u32(number)?
            }
        };
        Some((value, end + 2))
    } else if raw.starts_with("\r\n") {
        Some(('\n', 2))
    } else if raw.starts_with('\r') {
        Some(('\n', 1))
    } else {
        raw.chars().next().map(|c| (c, c.len_utf8()))
    }
}
struct RawCursor<'a> {
    raw: &'a str,
    decoded: &'a str,
    source: usize,
    text: usize,
}
impl RawCursor<'_> {
    fn advance(&mut self, target: usize) -> Result<usize, ObjectError> {
        while self.text < target {
            let (ch, len) = xml_scalar(self.raw.get(self.source..).ok_or_else(unsupported)?)
                .ok_or_else(unsupported)?;
            if !self
                .decoded
                .get(self.text..)
                .is_some_and(|s| s.starts_with(ch))
            {
                return Err(unsupported());
            }
            self.source += len;
            self.text += ch.len_utf8();
        }
        if self.text != target {
            return Err(unsupported());
        }
        Ok(self.source)
    }
}
fn patch_raw(
    raw: &str,
    decoded: &str,
    ranges: &[Range<usize>],
    replacement: &str,
) -> Result<String, ObjectError> {
    let escaped = escape(replacement)?;
    let removed = ranges.iter().map(Range::len).sum::<usize>();
    let capacity = raw
        .len()
        .saturating_sub(removed)
        .saturating_add(ranges.len().saturating_mul(escaped.len()));
    let mut output = String::with_capacity(capacity);
    let mut previous = 0;
    let plain = raw == decoded;
    let mut cursor = RawCursor {
        raw,
        decoded,
        source: 0,
        text: 0,
    };
    for range in ranges {
        if &decoded[range.clone()] == replacement {
            continue;
        }
        let (start, end) = if plain {
            (range.start, range.end)
        } else {
            (cursor.advance(range.start)?, cursor.advance(range.end)?)
        };
        output.push_str(&raw[previous..start]);
        output.push_str(&escaped);
        previous = end;
    }
    if !plain && cursor.advance(decoded.len())? != raw.len() {
        return Err(unsupported());
    }
    output.push_str(&raw[previous..]);
    Ok(output)
}
struct PreparedReplacement {
    after: String,
    raw: String,
    occurrences: usize,
}
fn prepare_replacement(
    old: &super::Cell,
    source: &str,
    ranges: &[Range<usize>],
    new: &str,
) -> Result<Option<PreparedReplacement>, ObjectError> {
    let after = replacement(&old.text, ranges, new)?;
    if after == old.text {
        return Ok(None);
    }
    let raw = patch_raw(
        source.get(old.range.clone()).ok_or_else(unsupported)?,
        &old.text,
        ranges,
        new,
    )?;
    Ok(Some(PreparedReplacement {
        after,
        raw,
        occurrences: ranges.len(),
    }))
}
fn append_change(
    receipt: &mut ReplaceTextReceipt,
    edits: &mut Vec<(Range<usize>, String)>,
    preview_bytes: &mut usize,
    old: super::Cell,
    prepared: Option<PreparedReplacement>,
    (row, column): (u32, u32),
) -> Result<(), ObjectError> {
    let Some(prepared) = prepared else {
        receipt.unchanged_cells += 1;
        return Ok(());
    };
    *preview_bytes = preview_bytes.saturating_add(old.text.len() + prepared.after.len());
    if receipt.cells.len() >= MAX_CHANGES || *preview_bytes > MAX_PREVIEW_BYTES {
        return Err(invalid("replacement", "too_large"));
    }
    edits.push((old.range, prepared.raw));
    receipt.cells.push(ReplacedCell {
        row,
        column,
        before: old.text,
        after: prepared.after,
        occurrences: prepared.occurrences,
    });
    Ok(())
}
const fn bounded_index(value: u32, limit: u32) -> Result<(), ObjectError> {
    if value >= limit {
        return Err(invalid("replacement", "too_large"));
    }
    Ok(())
}
fn replace_plan(
    bytes: &[u8],
    request: &ReplaceTextRequest,
) -> Result<StructurePlan<ReplaceTextReceipt>, ObjectError> {
    request.validate()?;
    let source = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
    let doc = spreadsheet_xml(source)?;
    let root = doc.root_element();
    let formats = PlainFormats::read(root)?;
    let (plain, scoped) = bounds(root, &formats)?;
    let mut budget = MAX_MERGE_CHECKS;
    let query = if request.case_sensitive {
        Cow::Borrowed(request.query.as_str())
    } else {
        Cow::Owned(
            request
                .query
                .chars()
                .flat_map(char::to_lowercase)
                .collect::<String>(),
        )
    };
    let mut matcher = Matcher::new(&query, request);
    let mut receipt = ReplaceTextReceipt::default();
    let mut edits = Vec::new();
    let mut preview_bytes = 0usize;
    for (row_index, row) in indexed(children(root, SPREADSHEET, "rowsItem"), "index", false)? {
        bounded_index(row_index, 100_000)?;
        if request
            .range
            .is_some_and(|r| row_index < r.row || row_index > r.end_row)
        {
            continue;
        }
        let row = required(row, SPREADSHEET, "row")?;
        let row_formats = formats.row_formats(row);
        for (column, entry) in indexed(children(row, SPREADSHEET, "c"), "i", true)? {
            bounded_index(column, 4096)?;
            if request
                .range
                .is_some_and(|r| !r.contains(row_index, column))
            {
                continue;
            }
            let cell = required(entry, SPREADSHEET, "c")?;
            let Some(content) = localized(cell, &request.language)? else {
                continue;
            };
            let Some(text) = display_content(content) else {
                receipt.unexamined_cells += 1;
                continue;
            };
            let ranges = matcher.ranges(&text);
            if ranges.is_empty() {
                continue;
            }
            receipt.matched_cells += 1;
            receipt.occurrences += ranges.len();
            budget = budget
                .checked_sub(plain.len() + scoped.len())
                .ok_or_else(|| invalid("replacement", "spreadsheet_listing_too_complex"))?;
            let allowed = row_formats
                .as_ref()
                .is_ok_and(|f| formats.require_text(*f, cell, column).is_ok())
                && merge_anchor(&plain, row_index, column)
                && !scoped.iter().any(|m| {
                    (m.row..=m.end_row).contains(&row_index)
                        && (m.column..=m.end_column).contains(&column)
                })
                && translations(cell).is_ok_and(|items| {
                    items.get(request.language.as_str()).copied().flatten() == Some(content)
                });
            let old = if allowed {
                text_content(source, content).ok()
            } else {
                None
            };
            let Some(old) = old else {
                receipt.skipped_cells += 1;
                receipt.skipped_occurrences += ranges.len();
                continue;
            };
            if old.text != text {
                return Err(unsupported());
            }
            let prepared = prepare_replacement(&old, source, ranges, &request.replacement)?;
            append_change(
                &mut receipt,
                &mut edits,
                &mut preview_bytes,
                old,
                prepared,
                (row_index, column),
            )?;
        }
    }
    let next = (!edits.is_empty())
        .then(|| apply_byte_edits(bytes, edits, MAX_PREVIEW_BYTES * 5))
        .transpose()?;
    Ok(StructurePlan { next, receipt })
}

impl ProjectSession {
    /// Review or atomically publish literal replacements of localized plain cells.
    /// # Errors
    /// Rejects invalid requests, stale reviews, unsupported layouts and excessive batches.
    pub fn replace_spreadsheet_text(
        &mut self,
        id: &ObjectId,
        snapshot: &str,
        request: &ReplaceTextRequest,
        output: Option<&str>,
    ) -> Result<SpreadsheetReplaceTextEdit, ObjectError> {
        let result = self.edit_spreadsheet_structure(
            id,
            "spreadsheet-replace-text",
            snapshot,
            request,
            output,
            |bytes| replace_plan(bytes, request),
        )?;
        Ok(SpreadsheetReplaceTextEdit {
            snapshot: result.snapshot,
            output_snapshot: result.output_snapshot,
            result_snapshot: result.result_snapshot,
            changed: result.changed,
            paths: result.paths,
            receipt: result.receipt,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SET: &str = "ec5659fd-ece2-4768-986a-fec291d05381";
    const TEXT: &str = "<c><f>1</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Товар &amp; ТОВАР</v8:content></v8:item><v8:item><v8:lang>en</v8:lang><v8:content>Товар</v8:content></v8:item></tl></c>";
    fn request() -> ReplaceTextRequest {
        ReplaceTextRequest {
            query: "товар".into(),
            replacement: "Материал <1>".into(),
            language: "ru".into(),
            case_sensitive: false,
            whole_cell: false,
            range: None,
        }
    }
    fn fixture() -> String {
        format!(
            "<document xmlns='{SPREADSHEET}' xmlns:v8='{CORE}'><columns><size>6</size></columns><columns><id>{SET}</id><size>6</size></columns><rowsItem><index>4</index><row><columnsID>{SET}</columnsID><c>{TEXT}</c><c>{TEXT}</c><c>{TEXT}</c><c>{}</c><c>{TEXT}</c><c><c><parameter>Товар</parameter></c></c></row></rowsItem><format/><format><fillType>Template</fillType></format><merge><r>4</r><c>1</c><w>1</w></merge><merge><columnsID>{SET}</columnsID><r>4</r><c>4</c></merge><unknown keep='1'/></document>",
            TEXT.replace("<f>1</f>", "<f>2</f>")
        )
    }
    #[test]
    fn atomic_literal_replace_preserves_other_languages_and_protected_cells() {
        let source = fixture();
        let plan = replace_plan(source.as_bytes(), &request()).unwrap();
        let receipt = plan.receipt;
        assert_eq!(
            (
                receipt.matched_cells,
                receipt.occurrences,
                receipt.skipped_cells,
                receipt.skipped_occurrences
            ),
            (5, 10, 3, 6)
        );
        assert_eq!(
            receipt.cells.iter().map(|c| c.column).collect::<Vec<_>>(),
            [0, 1]
        );
        let result = String::from_utf8(plan.next.unwrap()).unwrap();
        assert_eq!(
            result
                .matches("Материал &lt;1&gt; &amp; Материал &lt;1&gt;")
                .count(),
            2
        );
        assert_eq!(result.matches("<v8:content>Товар</v8:content>").count(), 5);
        assert_eq!(result.matches("Товар &amp; ТОВАР").count(), 3);
        assert!(
            result.contains("<parameter>Товар</parameter>")
                && result.contains("<unknown keep='1'/>")
        );
    }
    #[test]
    fn range_whole_cell_and_noop() {
        let source = fixture();
        let mut r = request();
        r.range = Some(ReplaceRange {
            row: 4,
            column: 1,
            end_row: 4,
            end_column: 1,
        });
        let p = replace_plan(source.as_bytes(), &r).unwrap();
        assert_eq!(p.receipt.cells.len(), 1);
        assert_eq!(p.receipt.cells[0].column, 1);
        r.whole_cell = true;
        let p = replace_plan(source.as_bytes(), &r).unwrap();
        assert!(p.next.is_none() && p.receipt.matched_cells == 0);
        r.whole_cell = false;
        r.case_sensitive = true;
        r.query = "Товар".into();
        r.replacement = "Товар".into();
        let p = replace_plan(source.as_bytes(), &r).unwrap();
        assert!(p.next.is_none());
        assert_eq!(p.receipt.unchanged_cells, 1);
    }
    #[test]
    fn unicode_lowercase_boundaries_and_literal_nonoverlap() {
        let mut r = request();
        r.query = "i".into();
        let mut m = Matcher::new("i", &r);
        let ranges = m.ranges("İ i I");
        assert_eq!(ranges, &[3..4, 5..6]);
        assert_eq!(replacement("İ i I", ranges, "x").unwrap(), "İ x x");
        let mut m = Matcher::new("i\u{307}", &r);
        assert_eq!(m.ranges("İ"), std::slice::from_ref(&(0..2)));
        r.case_sensitive = true;
        let mut m = Matcher::new("ana", &r);
        assert_eq!(m.ranges("banana"), std::slice::from_ref(&(1..4)));
    }
    #[test]
    fn unmatched_entity_spelling_and_raw_newlines_are_not_rewritten() {
        let raw = "Товар &amp; &#x41; \r\n товар &#65; > &quot;x&quot;";
        let decoded = "Товар & A \n товар A > \"x\"";
        let r = request();
        let mut m = Matcher::new("товар", &r);
        assert_eq!(
            patch_raw(raw, decoded, m.ranges(decoded), "Материал &").unwrap(),
            "Материал &amp; &amp; &#x41; \r\n Материал &amp; &#65; > &quot;x&quot;"
        );
        let raw = "X &#x41; A";
        let decoded = "X A A";
        let r = ReplaceTextRequest {
            query: "A".into(),
            case_sensitive: true,
            ..request()
        };
        let mut m = Matcher::new("A", &r);
        assert_eq!(
            patch_raw(raw, decoded, m.ranges(decoded), "A").unwrap(),
            raw
        );
        assert!(patch_raw("X &unknown;", "X A", m.ranges("X A"), "B").is_err());
    }
    #[test]
    fn input_and_review_limits_are_explicit() {
        let source = fixture();
        let mut r = request();
        r.query.clear();
        assert!(replace_plan(source.as_bytes(), &r).is_err());
        r.query = "товар".into();
        r.replacement = "a".repeat(TEXT_LIMIT);
        assert!(replace_plan(source.as_bytes(), &r).is_err());
        r.replacement = "x".into();
        r.range = Some(ReplaceRange {
            row: 5,
            column: 0,
            end_row: 4,
            end_column: 1,
        });
        assert!(replace_plan(source.as_bytes(), &r).is_err());
        let oversized = source.replace("Товар &amp; ТОВАР", &"а".repeat(TEXT_LIMIT));
        r.range = None;
        let p = replace_plan(oversized.as_bytes(), &r).unwrap();
        assert_eq!(p.receipt.unexamined_cells, 5);
        assert!(p.next.is_none());
    }
}
