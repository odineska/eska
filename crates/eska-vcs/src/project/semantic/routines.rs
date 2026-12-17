//! Conservative BSL routine snapshots for semantic comparison.

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum RoutineKind {
    Method,
    Function,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct RoutineSnapshot {
    pub(super) kind: RoutineKind,
    pub(super) name: String,
    pub(super) body: String,
    pub(super) line: usize,
    pub(super) column: usize,
}

type RoutineKey = (RoutineKind, String);

#[derive(Default)]
pub(super) struct ModuleSnapshot {
    pub(super) routines: BTreeMap<RoutineKey, RoutineSnapshot>,
    outside: Vec<(usize, String)>,
    order: Vec<RoutineKey>,
}

impl ModuleSnapshot {
    /// Do not hide global variables, annotations, preprocessor directives or routine reordering.
    pub(super) fn has_same_uncovered_content(&self, other: &Self) -> bool {
        self.outside == other.outside
            && self
                .order
                .iter()
                .filter(|key| other.routines.contains_key(*key))
                .eq(other
                    .order
                    .iter()
                    .filter(|key| self.routines.contains_key(*key)))
    }
}

#[cfg(test)]
fn parse_routines(contents: &[u8]) -> Option<BTreeMap<RoutineKey, RoutineSnapshot>> {
    parse_module(contents).map(|module| module.routines)
}

/// Parse only unambiguous top-level BSL declarations and their complete bodies.
pub(super) fn parse_module(contents: &[u8]) -> Option<ModuleSnapshot> {
    let text = std::str::from_utf8(contents)
        .ok()?
        .trim_start_matches('\u{feff}');
    let mut lines = text.lines().enumerate();
    let mut module = ModuleSnapshot::default();
    while let Some((line_index, line)) = lines.next() {
        let Some((kind, name, column)) = routine_declaration(line) else {
            if !line.trim().is_empty() {
                module
                    .outside
                    .push((module.order.len(), line.trim_end().to_owned()));
            }
            continue;
        };
        let mut body = line.trim_end().to_owned();
        loop {
            let (_, line) = lines.next()?;
            body.push('\n');
            body.push_str(line.trim_end());
            if routine_end(line, kind) {
                break;
            }
        }
        let key = (kind, name.to_lowercase());
        module.order.push(key.clone());
        if module
            .routines
            .insert(
                key,
                RoutineSnapshot {
                    kind,
                    name,
                    body,
                    line: line_index + 1,
                    column,
                },
            )
            .is_some()
        {
            return None;
        }
    }
    Some(module)
}

/// Recognize Russian and English BSL declaration keywords at the start of a line.
fn routine_declaration(line: &str) -> Option<(RoutineKind, String, usize)> {
    let trimmed = line.trim_start();
    if trimmed.starts_with("//") {
        return None;
    }
    let lowered = trimmed.to_lowercase();
    let async_prefix = ["асинх ", "async "]
        .into_iter()
        .find(|prefix| lowered.starts_with(prefix));
    let declaration = async_prefix.map_or(trimmed, |prefix| &trimmed[prefix.len()..]);
    let lowered = declaration.to_lowercase();
    let (kind, keyword) = [
        (RoutineKind::Method, "процедура "),
        (RoutineKind::Method, "procedure "),
        (RoutineKind::Function, "функция "),
        (RoutineKind::Function, "function "),
    ]
    .into_iter()
    .find(|(_, keyword)| lowered.starts_with(keyword))?;
    let remainder = &declaration[keyword.len()..];
    let name = remainder.split_once('(')?.0.trim();
    (!name.is_empty()
        && name
            .chars()
            .all(|value| value == '_' || value.is_alphanumeric()))
    .then(|| {
        let indentation = line.chars().count() - trimmed.chars().count();
        let async_width = async_prefix.map_or(0, |prefix| prefix.chars().count());
        (kind, name.to_owned(), indentation + async_width + 1)
    })
}

/// Recognize the matching Russian or English end keyword.
fn routine_end(line: &str, kind: RoutineKind) -> bool {
    let lowered = line.trim_start().to_lowercase();
    let keyword = match kind {
        RoutineKind::Method => ["конецпроцедуры", "endprocedure"],
        RoutineKind::Function => ["конецфункции", "endfunction"],
    };
    keyword.iter().any(|keyword| {
        lowered.strip_prefix(keyword).is_some_and(|suffix| {
            suffix.is_empty()
                || suffix.starts_with(char::is_whitespace)
                || suffix.starts_with(';')
                || suffix.starts_with("//")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::{RoutineKind, parse_routines};

    /// BSL parsing distinguishes procedure and function lifecycle without matching comments.
    #[test]
    fn parses_complete_russian_and_english_routines() {
        let routines = parse_routines(
            "// Процедура Ложная()\nПроцедура Выполнить()\nКонецПроцедуры\nFunction Value()\n    Return 1;\nEndFunction\n"
                .as_bytes(),
        )
        .expect("valid routines");

        assert!(routines.contains_key(&(RoutineKind::Method, "выполнить".to_owned())));
        assert!(routines.contains_key(&(RoutineKind::Function, "value".to_owned())));
        assert_eq!(routines.len(), 2);
    }

    /// Incomplete BSL is rejected so callers retain only the reliable module event.
    #[test]
    fn rejects_incomplete_routine_body() {
        assert!(parse_routines("Процедура Выполнить()\n".as_bytes()).is_none());
    }

    /// Line endings and trailing spaces are presentation; indentation and body text are not.
    #[test]
    fn normalizes_line_endings_without_changing_body_content() {
        let source = "Async Function Value()\n    Return 1;\nEndFunction";
        let expected = parse_routines(source.as_bytes()).unwrap();
        let formatted = "Async Function Value()  \r\n    Return 1;\t\r\nEndFunction \r\n";
        assert_eq!(parse_routines(formatted.as_bytes()).unwrap(), expected);
        assert_eq!(expected.values().next().unwrap().body, source);
        assert_ne!(
            parse_routines(source.replace("    Return", "  Return").as_bytes()).unwrap(),
            expected
        );
    }

    /// Declaration coordinates are one-based and point to the procedure/function keyword.
    #[test]
    fn records_keyword_coordinates_for_lf_crlf_and_async_declarations() {
        let lf = parse_routines(
            "// heading\n  Асинх Функция Значение()\nКонецФункции\n\tProcedure Run()\nEndProcedure"
                .as_bytes(),
        )
        .unwrap();
        let crlf = parse_routines(
            "// heading\r\n  Асинх Функция Значение()\r\nКонецФункции\r\n\tProcedure Run()\r\nEndProcedure\r\n"
                .as_bytes(),
        )
        .unwrap();

        assert_eq!(lf, crlf);
        let function = &lf[&(RoutineKind::Function, "значение".to_owned())];
        assert_eq!((function.line, function.column), (2, 9));
        let procedure = &lf[&(RoutineKind::Method, "run".to_owned())];
        assert_eq!((procedure.line, procedure.column), (4, 2));
    }

    /// Ambiguous names and malformed input retain the module-level fallback.
    #[test]
    fn rejects_duplicates_invalid_utf8_and_wrong_end_keyword() {
        assert!(
            parse_routines(b"Procedure Run()\nEndProcedure\nProcedure RUN()\nEndProcedure")
                .is_none()
        );
        assert!(parse_routines(b"\xff").is_none());
        assert!(parse_routines(b"Function Value()\nEndProcedure").is_none());
        assert!(parse_routines(b"// no routines\r\n").unwrap().is_empty());
    }
}
