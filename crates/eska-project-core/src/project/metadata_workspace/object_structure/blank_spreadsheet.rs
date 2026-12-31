//! Canonical native blank `SpreadsheetDocument`, without accepting caller XML.
use super::{
    EditError, InitialTemplate, MetadataKind, ObjectError, ObjectId, ObjectPlan, ObjectRequest,
    ObjectResult, PreparedObject, ProjectSession,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BlankSpreadsheetSpec {
    pub name: String,
    #[serde(default)]
    pub parent: Option<ObjectId>,
    pub rows: u32,
    pub columns: u32,
    pub language: String,
}

const fn invalid_blank() -> ObjectError {
    crate::project::metadata_objects::invalid("spreadsheet", "unsupported_blank_spreadsheet")
}

fn payload(spec: &BlankSpreadsheetSpec) -> Result<Vec<u8>, ObjectError> {
    if spec.rows > 100_000 || !(1..=4096).contains(&spec.columns) || spec.language != "ru" {
        return Err(invalid_blank());
    }
    let height = if spec.rows > 0 {
        format!("\t<height>{}</height>\r\n", spec.rows)
    } else {
        String::new()
    };
    Ok(format!(concat!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n",
        "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\" ",
        "xmlns:style=\"http://v8.1c.ru/8.1/data/ui/style\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" ",
        "xmlns:v8ui=\"http://v8.1c.ru/8.1/data/ui\" xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" ",
        "xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\r\n",
        "\t<languageSettings>\r\n\t\t<currentLanguage>ru</currentLanguage>\r\n\t\t<defaultLanguage>ru</defaultLanguage>\r\n",
        "\t\t<languageInfo>\r\n\t\t\t<id>ru</id>\r\n\t\t\t<code>Русский</code>\r\n\t\t\t<description>Русский</description>\r\n\t\t</languageInfo>\r\n\t</languageSettings>\r\n",
        "\t<columns>\r\n\t\t<size>{}</size>\r\n\t</columns>\r\n",
        "\t<rowsItem>\r\n\t\t<index>0</index>\r\n\t\t<row>\r\n\t\t\t<empty>true</empty>\r\n\t\t</row>\r\n\t</rowsItem>\r\n",
        "\t<templateMode>true</templateMode>\r\n\t<defaultFormatIndex>1</defaultFormatIndex>\r\n{}\t<vgRows>{}</vgRows>\r\n",
        "\t<format>\r\n\t\t<width>72</width>\r\n\t</format>\r\n</document>"
    ), spec.columns,height,spec.rows).into_bytes())
}

fn owner_kind(spec: &BlankSpreadsheetSpec) -> Result<Option<MetadataKind>, ObjectError> {
    let Some(owner) = &spec.parent else {
        return Ok(None);
    };
    let id = owner.as_str();
    if id.contains('/') {
        return Err(invalid_blank());
    }
    if id.starts_with("document:") {
        Ok(Some(MetadataKind::Document))
    } else if id.starts_with("report:") {
        Ok(Some(MetadataKind::Report))
    } else if id.starts_with("data-processor:") {
        Ok(Some(MetadataKind::DataProcessor))
    } else {
        Err(invalid_blank())
    }
}

fn verify_request(
    spec: &BlankSpreadsheetSpec,
    prepared: &PreparedObject,
) -> Result<(), ObjectError> {
    let ObjectRequest::Create {
        kind,
        name,
        parent,
        template,
        property_values,
        property_references,
        property_types,
    } = &prepared.request
    else {
        return Err(EditError::InvalidValue.into());
    };
    let expected = if spec.parent.is_some() {
        MetadataKind::Template
    } else {
        MetadataKind::CommonTemplate
    };
    if *kind != expected
        || *name != spec.name
        || *parent != spec.parent
        || template.is_some()
        || !property_values.is_empty()
        || !property_references.is_empty()
        || !property_types.is_empty()
    {
        return Err(EditError::Conflict.into());
    }
    Ok(())
}

impl ProjectSession {
    /// Reviewed creation of a blank template, using the same registration transaction as imports.
    /// # Errors
    /// Rejects unsupported owners, dimensions, language, XML profile or occupied names.
    pub fn preview_create_blank_spreadsheet(
        &self,
        spec: &BlankSpreadsheetSpec,
    ) -> Result<ObjectPlan, ObjectError> {
        let bytes = payload(spec)?;
        let owner = owner_kind(spec)?
            .zip(spec.parent.as_ref())
            .map(|(kind, id)| (id, kind));
        let initial = InitialTemplate::BlankSpreadsheet(&bytes, owner);
        let request = ObjectRequest::Create {
            kind: if owner.is_some() {
                MetadataKind::Template
            } else {
                MetadataKind::CommonTemplate
            },
            name: spec.name.clone(),
            parent: spec.parent.clone(),
            template: None,
            property_values: std::collections::BTreeMap::new(),
            property_references: std::collections::BTreeMap::new(),
            property_types: std::collections::BTreeMap::new(),
        };
        self.object_plan(&request, None, Some(initial))
    }

    /// Recreate canonical bytes from the exact semantic request and publish only the reviewed plan.
    /// # Errors
    /// Rejects unsupported or stale plans without publishing changes.
    pub fn apply_create_blank_spreadsheet(
        &mut self,
        spec: &BlankSpreadsheetSpec,
        prepared: &PreparedObject,
    ) -> Result<ObjectResult, ObjectError> {
        verify_request(spec, prepared)?;
        let bytes = payload(spec)?;
        let owner = owner_kind(spec)?
            .zip(spec.parent.as_ref())
            .map(|(kind, id)| (id, kind));
        self.publish_object_plan(
            prepared,
            Some(InitialTemplate::BlankSpreadsheet(&bytes, owner)),
        )
    }
}
