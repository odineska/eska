//! A narrow writer for the existing point size of an evidenced `StyleItem` font descriptor.

use roxmltree::{Attribute, Node};

use super::{EditError, EditPlan, Replacement, patch, schema};

const UI: &str = "http://v8.1c.ru/8.1/data/ui";
const SYSTEM_FONTS: &str = "http://v8.1c.ru/8.1/data/ui/fonts/system";

fn matches_qname(node: Node<'_, '_>, token: &str, namespace: &str, name: &str) -> bool {
    token.split_once(':').is_some_and(|(prefix, local)| {
        local == name && node.lookup_namespace_uri(Some(prefix)) == Some(namespace)
    })
}

/// Restrict this editor to 1–72 pt, with one optional fractional digit.
pub fn canonical(input: &str) -> Option<String> {
    let (whole, fraction) = input
        .split_once(['.', ','])
        .map_or((input, None), |(whole, fraction)| (whole, Some(fraction)));
    if !(1..=2).contains(&whole.len())
        || whole.starts_with('0')
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let whole_points = whole.parse::<u8>().ok()?;
    let tenth = match fraction.map(str::as_bytes) {
        None => 0,
        Some([digit]) if digit.is_ascii_digit() => digit - b'0',
        Some(_) => return None,
    };
    (10..=720)
        .contains(&(u16::from(whole_points) * 10 + u16::from(tenth)))
        .then(|| {
            if tenth == 0 {
                whole.to_owned()
            } else {
                format!("{whole}.{tenth}")
            }
        })
}

pub fn height<'a, 'input>(input: &str, value: Node<'a, 'input>) -> Option<Attribute<'a, 'input>> {
    let properties = value.parent_element()?;
    let owner = properties.parent_element()?;
    let root = owner.parent_element()?;
    let unique = |name| {
        let mut rows = properties
            .children()
            .filter(|row| row.has_tag_name((schema::MD, name)));
        rows.next().filter(|_| rows.next().is_none())
    };
    let kind = unique("Type")?;
    if value != unique("Value")?
        || !properties.has_tag_name((schema::MD, "Properties"))
        || !owner.has_tag_name((schema::MD, "StyleItem"))
        || !root.has_tag_name((schema::MD, "MetaDataObject"))
        || root.attribute("version") != Some("2.20")
        || kind.text() != Some("Font")
        || kind.attributes().len() != 0
        || kind.children().count() != 1
        || !matches_qname(value, value.attribute((schema::XSI, "type"))?, UI, "Font")
    {
        return None;
    }
    literal_height(input, value, true)
}

/// Find the existing height in the native font shape shared by descriptors and style payloads.
pub fn literal_height<'a, 'input>(
    input: &str,
    value: Node<'a, 'input>,
    has_type: bool,
) -> Option<Attribute<'a, 'input>> {
    if value.children().next().is_some()
        || !matches_qname(
            value,
            value.attribute("ref")?,
            SYSTEM_FONTS,
            "DefaultGUIFont",
        )
        || value.attribute("kind") != Some("WindowsFont")
        || value
            .attributes()
            .any(|attr| match (attr.namespace(), attr.name()) {
                (Some(schema::XSI), "type") => !has_type,
                (None, "ref" | "height" | "kind") => false,
                (None, "bold" | "italic" | "underline" | "strikeout") => {
                    !matches!(attr.value(), "true" | "false")
                }
                _ => true,
            })
    {
        return None;
    }
    let height = value.attribute_node("height")?;
    // Do not rewrite an entity, attribute normalization, or unsupported native representation.
    let literal = input.get(height.range_value())?;
    if literal != height.value() || literal.contains(',') {
        return None;
    }
    canonical(literal)?;
    Some(height)
}

pub(super) fn replace(input: &str, node: Node<'_, '_>, next: &str) -> Result<EditPlan, EditError> {
    let attr = height(input, node).ok_or(EditError::UnsupportedValue)?;
    let value = canonical(next).ok_or(EditError::InvalidValue)?;
    let current = canonical(attr.value()).ok_or(EditError::UnsupportedValue)?;
    let changes = (value != current).then(|| Replacement {
        range: attr.range_value(),
        text: value,
    });
    patch::replacements_plan(input, changes.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NATIVE: &str = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"
        xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:v8ui="http://v8.1c.ru/8.1/data/ui"
        xmlns:sys="http://v8.1c.ru/8.1/data/ui/fonts/system" version="2.20">
        <StyleItem><Properties><Type>Font</Type>
        <Value xsi:type="v8ui:Font" ref="sys:DefaultGUIFont" height="16" bold="false" underline="true" kind="WindowsFont"/>
        </Properties></StyleItem></MetaDataObject>"#;

    fn patch(input: &str, value: &str) -> Result<String, EditError> {
        let doc = roxmltree::Document::parse(input).unwrap();
        let node = doc
            .descendants()
            .find(|node| node.has_tag_name((schema::MD, "Value")))
            .unwrap();
        Ok(replace(input, node, value)?.output().to_owned())
    }

    #[test]
    fn font_height_positive_fraction_is_canonical_and_changes_only_attribute_bytes() {
        for input in ["18.5", "18,5"] {
            assert_eq!(
                patch(NATIVE, input).unwrap(),
                NATIVE.replace("height=\"16\"", "height=\"18.5\"")
            );
        }
        assert_eq!(patch(NATIVE, "16,0").unwrap(), NATIVE);
        for unknown in [
            "", "0", "0.5", "73", "72.1", "18,", ".5", "18.5.0", "18.50", "-18", "+18", "18e1",
            "18 ", "018", "١٨",
        ] {
            assert!(
                matches!(patch(NATIVE, unknown), Err(EditError::InvalidValue)),
                "{unknown}"
            );
        }
    }

    #[test]
    fn equivalent_height_keeps_the_existing_decimal_literal_byte_exact() {
        let explicit_zero = NATIVE.replace("height=\"16\"", "height=\"16.0\"");
        for input in ["16", "16.0", "16,0"] {
            assert_eq!(
                patch(&explicit_zero, input).unwrap(),
                explicit_zero,
                "{input}"
            );
        }
    }

    #[test]
    fn would_not_invent_or_replace_unconfirmed_font_representations() {
        for (old, new) in [
            (" height=\"16\"", ""),
            ("height=\"16\"", "height=\"&#49;6\""),
            ("height=\"16\"", "height=\"16\" faceName=\"Tahoma\""),
            ("height=\"16\"", "height=\"16,5\""),
            ("height=\"16\"", "height=\"16.55\""),
            ("sys:DefaultGUIFont", "sys:IconFont"),
            ("WindowsFont", "AutoFont"),
            ("v8ui:Font", "v8ui:Color"),
            ("<Type>Font</Type>", "<Type>Color</Type>"),
            ("<Type>Font</Type>", "<Type>Font</Type><Type>Font</Type>"),
            ("2.20", "2.22"),
        ] {
            assert!(
                matches!(
                    patch(&NATIVE.replace(old, new), "18.5"),
                    Err(EditError::UnsupportedValue)
                ),
                "{old} -> {new}"
            );
        }
    }
}
