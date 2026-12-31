//! Read-only lexical references to spreadsheet named objects. "Explicit" means an
//! exact literal getter chain, not proof of runtime dispatch or dynamic code.
use super::{Kind, Token, lex, same_name};
use serde::Serialize;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutReferenceKind {
    Area,
    Parameter,
    Drawing,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutReference {
    pub line: usize,
    pub column: usize,
    pub end_column: usize,
    pub confidence: &'static str,
    pub syntax: &'static str,
}

fn symbol(token: Option<&&Token<'_>>, c: char) -> bool {
    token.is_some_and(|t| t.kind == Kind::Symbol(c))
}
fn word(token: Option<&&Token<'_>>, words: &[&str]) -> bool {
    token.is_some_and(|t| t.word(words))
}

fn literal<'a>(token: &Token<'a>) -> Option<&'a str> {
    (token.kind == Kind::Literal)
        .then(|| token.text.strip_prefix('"')?.strip_suffix('"'))
        .flatten()
        .filter(|v| !v.contains(['"', '\r', '\n']))
}

// Find the exact common-template receiver of a direct call, never guess a
// variable, another named template, extension scope, or a qualified getter.
fn explicit_template<'a>(tokens: &[&Token<'a>], member: usize) -> Option<&'a str> {
    let start = member.checked_sub(5)?;
    if word(
        tokens.get(start),
        &["ПолучитьОбщийМакет", "GetCommonTemplate"],
    ) && (start == 0 || !symbol(tokens.get(start - 1), '.'))
        && symbol(tokens.get(start + 1), '(')
        && symbol(tokens.get(start + 3), ')')
        && symbol(tokens.get(start + 4), '.')
    {
        tokens.get(start + 2).and_then(|t| literal(t))
    } else {
        None
    }
}
fn area_receiver<'a>(tokens: &[&Token<'a>], member: usize) -> Option<&'a str> {
    let start = member.checked_sub(5)?;
    if word(tokens.get(start), &["ПолучитьОбласть", "GetArea"])
        && symbol(tokens.get(start + 1), '(')
        && tokens.get(start + 2).and_then(|t| literal(t)).is_some()
        && symbol(tokens.get(start + 3), ')')
        && symbol(tokens.get(start + 4), '.')
    {
        explicit_template(tokens, start)
    } else {
        None
    }
}

fn literal_component(token: &Token<'_>, name: &str, intersection: bool) -> Option<Range<usize>> {
    let value = literal(token)?;
    let mut offset = token.range.start + 1;
    let parts = value.split(if intersection { '|' } else { '\0' });
    for part in parts {
        if same_name(part, name) {
            return Some(offset..offset + part.len());
        }
        offset += part.len() + 1;
    }
    None
}

#[derive(Default)]
struct Position {
    offset: usize,
    line: usize,
    column: usize,
}
impl Position {
    fn next(
        &mut self,
        input: &str,
        range: Range<usize>,
        confidence: &'static str,
        syntax: &'static str,
    ) -> LayoutReference {
        for (i, ch) in input[self.offset..range.start].char_indices() {
            if ch == '\n' {
                self.line += 1;
                self.column = 0;
            } else if ch != '\u{feff}' || self.offset + i != 0 {
                self.column += ch.len_utf16();
            }
        }
        self.offset = range.start;
        LayoutReference {
            line: self.line,
            column: self.column,
            end_column: self.column + input[range].encode_utf16().count(),
            confidence,
            syntax,
        }
    }
}

/// Find executable method/property syntax only. Literal names copied into
/// unrelated strings, comments and quoted query text never become usages.
/// A literal lookup is an explicit syntactic target; everything with an
/// unresolved receiver is a candidate. Dynamic references remain unknowable.
pub fn layout_references(
    input: &str,
    template: Option<&str>,
    kind: LayoutReferenceKind,
    name: &str,
    max_results: usize,
) -> Option<(Vec<LayoutReference>, bool)> {
    let all = lex::tokenize(input)?;
    let tokens: Vec<_> = all.iter().filter(|t| t.kind != Kind::Comment).collect();
    let mut result = Vec::new();
    let mut position = Position::default();
    for (i, token) in tokens.iter().enumerate() {
        let mut range = None;
        let mut target = None;
        let mut syntax = "";
        match kind {
            LayoutReferenceKind::Area
                if token.word(&["ПолучитьОбласть", "GetArea"])
                    && i > 0
                    && symbol(tokens.get(i - 1), '.')
                    && symbol(tokens.get(i + 1), '(')
                    && symbol(tokens.get(i + 3), ')') =>
            {
                range = tokens
                    .get(i + 2)
                    .and_then(|t| literal_component(t, name, true));
                target = explicit_template(&tokens, i);
                syntax = "getArea";
            }
            LayoutReferenceKind::Parameter | LayoutReferenceKind::Drawing
                if token.kind == Kind::Word
                    && same_name(token.text, name)
                    && i >= 3
                    && symbol(tokens.get(i - 1), '.')
                    && symbol(tokens.get(i - 3), '.') =>
            {
                let container = i - 2;
                let valid = if kind == LayoutReferenceKind::Parameter {
                    word(tokens.get(container), &["Параметры", "Parameters"])
                } else {
                    word(tokens.get(container), &["Рисунки", "Drawings"])
                };
                if valid {
                    range = Some(token.range.clone());
                    target = explicit_template(&tokens, container)
                        .or_else(|| area_receiver(&tokens, container));
                    syntax = if kind == LayoutReferenceKind::Parameter {
                        "parameterProperty"
                    } else {
                        "drawingProperty"
                    };
                }
            }
            LayoutReferenceKind::Parameter | LayoutReferenceKind::Drawing
                if i >= 2
                    && symbol(tokens.get(i - 1), '.')
                    && symbol(tokens.get(i + 1), '(')
                    && (symbol(tokens.get(i + 3), ')') || symbol(tokens.get(i + 3), ',')) =>
            {
                let container = i
                    .checked_sub(2)
                    .filter(|&j| j >= 1 && symbol(tokens.get(j - 1), '.'));
                if let Some(container) = container {
                    let parameter = kind == LayoutReferenceKind::Parameter
                        && token.word(&["Вставить", "Insert", "Свойство", "Property"])
                        && word(tokens.get(container), &["Параметры", "Parameters"]);
                    let drawing = kind == LayoutReferenceKind::Drawing
                        && token.word(&["Найти", "Find"])
                        && word(tokens.get(container), &["Рисунки", "Drawings"]);
                    if parameter || drawing {
                        range = tokens
                            .get(i + 2)
                            .and_then(|t| literal_component(t, name, false));
                        target = explicit_template(&tokens, container)
                            .or_else(|| area_receiver(&tokens, container));
                        syntax = if parameter {
                            "parameterLookup"
                        } else {
                            "drawingLookup"
                        };
                    }
                }
            }
            _ => {}
        }
        if let Some(range) = range {
            if target.is_some_and(|known| template.is_none_or(|name| !same_name(known, name))) {
                continue;
            }
            let explicit = target.is_some();
            if result.len() == max_results {
                return Some((result, true));
            }
            result.push(position.next(
                input,
                range,
                if explicit {
                    "explicitTemplate"
                } else {
                    "candidate"
                },
                syntax,
            ));
        }
    }
    Some((result, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_common_chain_and_intersections_ignore_comments_and_strings() {
        let input = r#"// ПолучитьОбщийМакет("Счет").ПолучитьОбласть("Строка")
Текст = "ПолучитьОбласть(""Строка"")";
А = ПолучитьОбщийМакет("Счет").ПолучитьОбласть("Строка|Товар");
Б = Другой.ПолучитьОбласть("Строка");
В = ПолучитьОбщийМакет("Другой").ПолучитьОбласть("Строка");
Г = GetCommonTemplate("счет").GetArea("Товар|строка");"#;
        let (r, truncated) =
            layout_references(input, Some("Счет"), LayoutReferenceKind::Area, "Строка", 10)
                .unwrap();
        assert!(!truncated);
        assert_eq!(r.len(), 3);
        assert_eq!((r[0].line, r[0].confidence), (2, "explicitTemplate"));
        assert_eq!((r[1].line, r[1].confidence), (3, "candidate"));
        assert_eq!((r[2].line, r[2].confidence), (5, "explicitTemplate"));
        assert_eq!(r[0].end_column - r[0].column, 6);
    }
    #[test]
    fn parameter_and_drawing_lookups_keep_roles_separate() {
        let input = r#"ПолучитьОбщийМакет("Счет").ПолучитьОбласть("Строка").Параметры.Товар = 1;
Область.Parameters.Товар = 2;
Область.Параметры.Вставить("Товар", 3);
ПолучитьОбщийМакет("Счет").Рисунки.Найти("Товар");
ПолучитьОбщийМакет("Счет").Drawings.Товар;"#;
        let (p, _) = layout_references(
            input,
            Some("Счет"),
            LayoutReferenceKind::Parameter,
            "Товар",
            10,
        )
        .unwrap();
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].confidence, "explicitTemplate");
        assert_eq!(p[1].confidence, "candidate");
        assert_eq!(p[2].syntax, "parameterLookup");
        let (d, _) = layout_references(
            input,
            Some("Счет"),
            LayoutReferenceKind::Drawing,
            "Товар",
            10,
        )
        .unwrap();
        assert_eq!(d.len(), 2);
        assert!(d.iter().all(|d| d.confidence == "explicitTemplate"));
        assert!(
            layout_references(
                input,
                Some("Счет"),
                LayoutReferenceKind::Drawing,
                "Товар",
                1
            )
            .unwrap()
            .1
        );
    }
}
