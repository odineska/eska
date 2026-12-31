//! Saved XDTO-package references of a Web service, not built-in namespace URIs.
use super::{K, ListMember, MAX_MEMBERS, READABLE, Row, XSI, member_parts};
use crate::project::{
    ProjectType,
    metadata_model::{MetadataProperty, MetadataValue, ObjectId},
    metadata_parser::ParsedObject,
    metadata_workspace::ProjectSession,
};

fn saved_packages(root: &ParsedObject) -> Option<&[MetadataProperty]> {
    let (_, field) =
        super::root_scalars::unique_field(root.properties.as_deref()?, "XDTOPackages")?;
    match &field.property.value {
        MetadataValue::Record(rows) if rows.len() <= MAX_MEMBERS => Some(rows),
        _ => None,
    }
}

fn package_row(index: usize, row: &MetadataProperty) -> Option<Row<'_>> {
    let plain = |field: &MetadataProperty, name| {
        field.key.namespace.as_deref() == Some(READABLE)
            && field.key.name == name
            && field.qualifiers.is_empty()
    };
    if !plain(row, "Item") {
        return None;
    }
    let MetadataValue::Record(fields) = &row.value else {
        return None;
    };
    let [presentation, check, value] = fields.as_slice() else {
        return None;
    };
    if !plain(presentation, "Presentation")
        || !matches!(&presentation.value, MetadataValue::Text(raw) if raw.is_empty())
        || !plain(check, "CheckState")
        || !matches!(&check.value, MetadataValue::Text(raw) if raw == "0")
        || value.key.namespace.as_deref() != Some(READABLE)
        || value.key.name != "Value"
    {
        return None;
    }
    let MetadataValue::TypedText { text: raw, key } = &value.value else {
        return None;
    };
    let [(attr, spelling)] = value.qualifiers.as_slice() else {
        return None;
    };
    if key.namespace.as_deref() != Some(READABLE)
        || key.name != "MDObjectRef"
        || attr.namespace.as_deref() != Some(XSI)
        || attr.name != "type"
        || spelling.trim() != spelling
        || !spelling.contains(':')
    {
        return None;
    }
    let parts = member_parts(raw)?;
    if !matches!(parts.as_slice(), [(K::XDTOPackage, _)]) {
        return None;
    }
    Some(Row {
        index: Some(index),
        parts,
    })
}

impl ProjectSession {
    /// Resolve package descriptors only. Never read the XDTO model or interpret
    /// a string namespace URI as a metadata identity.
    pub fn web_service_package_members(
        &mut self,
        id: &ObjectId,
        fields: &[MetadataProperty],
        mut emit: impl FnMut(ListMember<'_>),
    ) {
        if fields.is_empty()
            || fields.len() > MAX_MEMBERS
            || self.project().configuration().project_type() != ProjectType::Configuration
            || !self
                .object(id)
                .is_ok_and(|owner| owner.kind == K::WebService)
        {
            return;
        }
        let mut rows: Vec<_> = fields
            .iter()
            .enumerate()
            .filter_map(|(index, row)| package_row(index, row))
            .collect();
        if rows.is_empty() {
            return;
        }
        let Some(parsed) = self.list_owner(id) else {
            return;
        };
        if self.verify_source(id).is_err() {
            return;
        }
        let Some(root) = parsed.canonical_root(id) else {
            return;
        };
        if saved_packages(root) != Some(fields) {
            return;
        }
        rows.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
        self.resolve_rows(id, K::WebService, &rows, &mut emit);
    }
}
