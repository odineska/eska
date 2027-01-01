//! Formatting anchors source comments through an unchanged query token stream before checked source encoding.

use super::{
    CommentPlacement, LineEnding, QueryError, QueryIdentity,
    constructor::lex::{self, Kind, Token},
    editing::{plan_resolved, resolve},
};
use crate::project::metadata_edit::EditPlan;

/// Encode a formatted query into one selected owner without serializing surrounding XML or BSL.
///
/// # Errors
/// Rejects a stale owner, changed token values and ambiguous source-comment anchors.
pub fn format_plan(
    input: &str,
    expected_snapshot: &str,
    identity: &QueryIdentity,
    formatted: &str,
    line_ending: Option<LineEnding>,
) -> Result<EditPlan, QueryError> {
    if crate::project::metadata_edit::snapshot(input) != expected_snapshot {
        return Err(QueryError::Conflict);
    }
    let query = resolve(input, identity)?;
    if query.text == formatted {
        return plan_resolved(input, &query, formatted, &[], line_ending);
    }
    let bsl = matches!(identity, QueryIdentity::BslLiteral(_));
    let mut value = if bsl {
        formatted.replace("\r\n", "\n")
    } else {
        formatted.to_owned()
    };
    let (old, new) = matching_tokens(&query.text, &value)?;
    let mut decisions = query
        .comments
        .iter()
        .enumerate()
        .map(|(index, comment)| {
            let offset = anchor(&old, &new, comment.query_offset, &value)?;
            let offset = if bsl {
                value[..offset].rfind('\n').map_or(0, |at| at + 1)
            } else {
                offset
            };
            Ok(CommentPlacement {
                comment: index,
                query_offset: Some(offset),
            })
        })
        .collect::<Result<Vec<_>, QueryError>>()?;
    // BSL source comments require a physical continuation line; retain one query newline if needed.
    if bsl
        && decisions
            .iter()
            .any(|decision| decision.query_offset == Some(0))
    {
        value.insert(0, '\n');
        for decision in &mut decisions {
            decision.query_offset = decision.query_offset.map(|offset| offset + 1);
        }
    }
    if value == query.text
        && decisions
            .iter()
            .zip(&query.comments)
            .all(|(decision, comment)| decision.query_offset == Some(comment.query_offset))
    {
        decisions.clear();
    }
    plan_resolved(input, &query, &value, &decisions, line_ending)
}

/// Ensure a formatting-only replacement retains every token, identifier, literal and comment.
///
/// # Errors
/// Rejects altered tokens and significant whitespace.
pub fn check_format_tokens(original: &str, formatted: &str) -> Result<(), QueryError> {
    let (old, new) = matching_tokens(original, formatted)?;
    // The lexer separates punctuation. Preserve adjacency wherever whitespace can
    // alter parameter names, compound operators or a decimal literal.
    for (a, b) in old.windows(2).zip(new.windows(2)) {
        let sensitive = matches!(a[0].kind, Kind::Symbol('&'))
            || matches!(
                (a[0].kind, a[1].kind),
                (Kind::Symbol('<' | '>' | '!'), Kind::Symbol('=' | '>'))
            )
            || matches!(
                (a[0].kind, a[1].kind),
                (Kind::Number, Kind::Symbol('.')) | (Kind::Symbol('.'), Kind::Number)
            );
        if sensitive && (a[0].range.end == a[1].range.start) != (b[0].range.end == b[1].range.start)
        {
            return Err(QueryError::InvalidValue);
        }
    }
    Ok(())
}

fn matching_tokens(
    original: &str,
    formatted: &str,
) -> Result<(Vec<Token>, Vec<Token>), QueryError> {
    let old = lex::tokens(original).map_err(|_| QueryError::UnsupportedStructure)?;
    let new = lex::tokens(formatted).map_err(|_| QueryError::UnsupportedStructure)?;
    if old.len() != new.len()
        || !old.iter().zip(&new).all(|(a, b)| {
            let left = &original[a.range.clone()];
            let right = &formatted[b.range.clone()];
            a.kind == b.kind
                && (left == right
                    || a.kind == Kind::Word && left.to_lowercase() == right.to_lowercase())
        })
    {
        return Err(QueryError::InvalidValue);
    }
    Ok((old, new))
}

/// A whitespace anchor follows the next unchanged token; an interior XML comment retains its character offset.
fn anchor(old: &[Token], new: &[Token], offset: usize, value: &str) -> Result<usize, QueryError> {
    let index = old.partition_point(|token| token.range.end <= offset);
    let Some(token) = old.get(index) else {
        return Ok(value.len());
    };
    let current = &new[index];
    if offset <= token.range.start {
        return Ok(current.range.start);
    }
    let inner = offset - token.range.start;
    if inner > current.range.len() || !value.is_char_boundary(current.range.start + inner) {
        return Err(QueryError::CommentsRequireDecision);
    }
    Ok(current.range.start + inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructor_formatting_checks_identifiers_comments_literals_and_adjacency() {
        let original = "выбрать ДлинноеИмя.Поле КАК Поле, &Параметр, 1.25 // keep\nИЗ Таблица КАК ДлинноеИмя ГДЕ ДлинноеИмя.Поле >= 2";
        let formatted = "ВЫБРАТЬ\n  ДлинноеИмя.Поле КАК Поле, &Параметр, 1.25 // keep\nИЗ Таблица КАК ДлинноеИмя\nГДЕ ДлинноеИмя.Поле >= 2";
        assert!(check_format_tokens(original, formatted).is_ok());
        for invalid in [
            formatted.replace("ДлинноеИмя", "Д"),
            formatted.replace("&Параметр", "& Параметр"),
            formatted.replace("1.25", "1. 25"),
            formatted.replace(">=", "> ="),
            formatted.replace("// keep", "// changed"),
            formatted.replace("1.25", "1.26"),
        ] {
            assert!(
                check_format_tokens(original, &invalid).is_err(),
                "{invalid}"
            );
        }
    }
}
