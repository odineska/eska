//! One strict request contract for the Tools front end and the metadata component.

use std::path::PathBuf;

use eska_project_core::project::{
    forms::AuthoringSource,
    metadata_form_edit::{FormNodeKind, FormPropertiesSelector, FormTarget},
    metadata_model::ObjectId,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, clap::Args)]
pub struct Args {
    #[arg(long)]
    pub input: PathBuf,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

pub const SOURCES: [&str; 5] = ["property", "qualifier", "name", "kind", "event"];
pub const VERSION: u32 = 1;
pub const INPUT_LIMIT: u64 = 8 * 1024 * 1024;

/// Decode without losing repeated keys or integer precision.
///
/// # Errors
/// Returns the position of malformed JSON, including duplicate fields.
pub fn decode(bytes: &[u8]) -> Result<Value, Value> {
    crate::json::parse_unique(bytes).map_err(|e| {
        json!({
            "kind":"invalid_json", "details":{"line":e.line(),"column":e.column()}
        })
    })
}

#[must_use]
pub fn node_kinds() -> Vec<&'static str> {
    FormNodeKind::all().map(FormNodeKind::as_str).collect()
}

pub struct Filter<'a> {
    pub source: AuthoringSource,
    pub name: &'a str,
}

pub struct Request<'a> {
    pub form: ObjectId,
    pub selector: FormPropertiesSelector,
    pub property: Option<Filter<'a>>,
}

fn invalid(field: &str) -> Value {
    json!({"kind":"invalid_field","details":{"field":field}})
}

fn text<'a>(input: &'a Value, field: &str) -> Result<&'a str, Value> {
    input
        .get(field)
        .ok_or_else(|| json!({"kind":"missing_field","details":{"field":field}}))?
        .as_str()
        .filter(|s| !s.is_empty() && !s.contains('\0'))
        .ok_or_else(|| invalid(field))
}

fn filter(value: &Value) -> Result<Filter<'_>, Value> {
    if value.as_object().is_none_or(|map| map.len() != 2) {
        return Err(invalid("property"));
    }
    let name = text(value, "name")?;
    text(value, "source")?;
    let source = AuthoringSource::deserialize(&value["source"]).map_err(|_| invalid("source"))?;
    Ok(Filter { source, name })
}

/// Validate the decoded object before opening a project. Tools extracts its
/// workspace selector first, so the component cannot receive two selections.
///
/// # Errors
/// Returns a locale-independent input failure for an invalid selector or filter.
pub fn request(input: &Value) -> Result<Request<'_>, Value> {
    let fields = input
        .as_object()
        .ok_or_else(|| json!({"kind":"invalid_arguments","details":{"expected":"object"}}))?;
    for key in fields.keys() {
        if !matches!(key.as_str(), "formId" | "target" | "nodeKind" | "property") {
            return Err(json!({"kind":"unknown_field","details":{"field":key}}));
        }
    }
    text(input, "formId")?;
    let form = ObjectId::deserialize(&input["formId"]).map_err(|_| invalid("formId"))?;
    let selector = match (fields.get("target"), fields.get("nodeKind")) {
        (Some(target), None) => {
            text(target, "kind")?;
            if target.get("name").is_some() {
                text(target, "name")?;
            }
            FormPropertiesSelector::Target(
                FormTarget::deserialize(target).map_err(|_| invalid("target"))?,
            )
        }
        (None, Some(kind)) => FormPropertiesSelector::NodeKind(
            FormNodeKind::deserialize(kind).map_err(|_| invalid("nodeKind"))?,
        ),
        _ => return Err(invalid("target")),
    };
    Ok(Request {
        form,
        selector,
        property: fields.get("property").map(filter).transpose()?,
    })
}
