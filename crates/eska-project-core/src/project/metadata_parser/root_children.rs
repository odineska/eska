//! Validate the common Designer `ChildObjects` payload during the depth check.
//! Anything outside this small XML subset takes the original full DOM path.
use super::{
    MAX_DESCRIPTOR_NODES, MD_NAMESPACE, MetadataKind, ObjectId, ParsedObject, parse_bounded_dom,
    root_object, summarize_reference_root,
};
use quick_xml::events::{BytesStart, Event};

// Bound the second parse if the projected root cannot confirm the splice.
const MAX_PROJECTION_BYTES: usize = 128 * 1024;
const PREFIXES: &[&str] = &["xr", "app", "v8", "xsi"];
const OPEN: &str = "<ChildObjects>";
const CLOSE: &str = "</ChildObjects>";

#[derive(Default)]
pub(super) struct Children {
    start: Option<usize>,
    end: Option<usize>,
    nodes: u32,
    fallback: bool,
}

impl Children {
    /// The envelope reader checks matching closing tags and depth for the whole file.
    /// Each streamed element or plain text event accounts for one DOM node.
    /// References, CDATA and other markup that could merge text force a full parse.
    pub(super) fn observe(&mut self, depth: usize, offset: usize, event: &Event<'_>) {
        if self.fallback || self.end.is_some() {
            return;
        }
        if self.start.is_none() {
            if depth == 2 && matches!(event, Event::Start(tag) if &**tag == "ChildObjects") {
                self.start = Some(offset);
            }
            return;
        }
        match event {
            Event::End(_) if depth == 3 => self.end = offset.checked_sub(CLOSE.len()),
            Event::End(_) => {}
            Event::Start(tag) | Event::Empty(tag) if simple_tag(tag) => self.nodes += 1,
            Event::Text(text) if plain(text) => self.nodes += 1,
            _ => self.fallback = true,
        }
    }

    pub(super) fn summary(
        &self,
        input: &str,
        id: &ObjectId,
        kind: MetadataKind,
        xml: &mut String,
    ) -> Option<ParsedObject> {
        let span = self.start?..self.end?;
        if self.fallback || span.is_empty() || !input.get(span.end..)?.starts_with(CLOSE) {
            return None;
        }
        let bytes = input.len() - span.len();
        if bytes > MAX_PROJECTION_BYTES {
            return None;
        }
        xml.clear();
        xml.reserve(bytes);
        xml.push_str(input.get(..span.start)?);
        xml.push_str(input.get(span.end..)?);
        let doc = parse_bounded_dom(xml, MAX_DESCRIPTOR_NODES.checked_sub(self.nodes)?).ok()?;
        // Confirm the exact splice belongs to a direct MD group. No namespace
        // declarations are allowed inside it, so all prefixes must bind here.
        let group_range = span.start.checked_sub(OPEN.len())?..span.start + CLOSE.len();
        let group = root_object(&doc)
            .ok()?
            .children()
            .find(|n| n.has_tag_name((MD_NAMESPACE, "ChildObjects")) && n.range() == group_range)?;
        for &prefix in PREFIXES {
            group.lookup_namespace_uri(Some(prefix))?;
        }
        let mut object = summarize_reference_root(&doc, id, kind).ok()?;
        object.range.end += span.len();
        Some(object)
    }
}

// Only ASCII names, inherited prefixes and distinct, double-quoted attributes.
// Even a nested Configuration with another prefix requires semantic validation.
fn simple_tag(tag: &BytesStart<'_>) -> bool {
    let name = tag.name().into_inner();
    let local = match name.split_once(':') {
        Some((prefix, local)) if PREFIXES.contains(&prefix) => local,
        None => name,
        _ => return false,
    };
    if local == "Configuration"
        || !local.starts_with(|c: char| c.is_ascii_alphabetic())
        || !local.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return false;
    }
    simple_attributes(tag.attributes_raw())
}

fn simple_attributes(attrs: &str) -> bool {
    if attrs.is_empty() {
        return true;
    }
    let Some((key, value)) = attrs.strip_suffix('"').and_then(|s| s.split_once("=\"")) else {
        return false;
    };
    let value = match key {
        " uuid" | " xsi:type" | " xsi:nil" => value,
        " name" => match value.split_once("\" category=\"") {
            Some((name, category)) if literal(name) => category,
            _ => value,
        },
        _ => return false,
    };
    literal(value)
}

fn literal(value: &str) -> bool {
    !value.contains('"') && plain(value)
}

// Exclude XML controls, escapes and any possible ]]> terminator. Rust str
// already excludes surrogate code points.
fn plain(s: &str) -> bool {
    !s.bytes()
        .any(|b| matches!(b, b'<' | b'&' | b']' | 0..=8 | 11 | 12 | 14..=31))
        && !s.contains(['\u{fffe}', '\u{ffff}'])
}

#[cfg(test)]
mod tests {
    use super::super::{parse_xml, reference_root_summary, scan_envelope};
    use super::*;

    #[test]
    fn document_root_summaries_stream_only_validated_children_and_restore_original_range() {
        for kind in [MetadataKind::Document, MetadataKind::Catalog] {
            root_summary_case(kind);
        }
    }

    fn root_summary_case(kind: MetadataKind) {
        let id = ObjectId::from_parts(None, kind.as_str(), "Order");
        let xml = format!(
            "\u{feff}<MetaDataObject xmlns='{MD_NAMESPACE}' xmlns:xr='urn:r' xmlns:xsi='urn:i'
             xmlns:app='urn:a' xmlns:v8='http://v8.1c.ru/8.1/data/core'>
             <Document uuid='original'><Properties><Name>Or<!--split-->der</Name>
             <Synonym><v8:item><v8:lang>en</v8:lang><v8:content>Order &amp; sale</v8:content></v8:item></Synonym>
             </Properties><ChildObjects>\r\n<Attribute uuid=\"id\"><Properties><Name>Сумма</Name>
             <xr:Info name=\"n\" category=\"t\"/><app:A xsi:nil=\"true\"/><v8:T xsi:type=\"other\"/>
             </Properties><ChildObjects><Form>F</Form></ChildObjects></Attribute>
             </ChildObjects></Document>\r\n</MetaDataObject>"
        ).replace("Document", kind.designer_tag());
        let mut scratch = String::from("previous descriptor");
        let mut children = Children::default();
        scan_envelope(&xml, |d, offset, event| children.observe(d, offset, event)).unwrap();
        let summary = children.summary(&xml, &id, kind, &mut scratch).unwrap();
        let document = parse_xml(&xml, MAX_DESCRIPTOR_NODES).unwrap();
        assert_eq!(
            summary,
            summarize_reference_root(&document, &id, kind).unwrap()
        );
        assert_eq!(summary.range, root_object(&document).unwrap().range());
        assert_eq!(summary.synonyms[0].content, "Order & sale");
        let retained = parse_xml(&scratch, MAX_DESCRIPTOR_NODES).unwrap();
        assert_eq!(
            document.descendants().count(),
            retained.descendants().count() + children.nodes as usize
        );

        for modified in [
            xml.replace("xmlns:xr", "xmlns:other"),
            xml.replace("uuid=\"id\"", "uuid=\"id\" uuid=\"bad\""),
            xml.replace("name=\"n\" category", "name=\"n\"category"),
            xml.replace("name=\"n\"", "name=\"a<b\""),
            xml.replace("app:A", "app:0"),
            xml.replace("app:A", "app:x:A"),
            xml.replace("Сумма", "x\u{b}y"),
            xml.replace("Сумма", "x\u{fffe}y"),
            xml.replace("Сумма", "a]]>b"),
            xml.replace("Сумма", "a &unknown; b"),
            xml.replace("Сумма", "<![CDATA[ok]]>"),
            xml.replace("Сумма", "a &amp; b"),
            xml.replace("Сумма", "<x:Form xmlns:x='urn:x'/>"),
            xml.replace("Сумма", "<Configuration/>"),
            xml.replace(
                &format!("</{}>", kind.designer_tag()),
                &format!("<ChildObjects/></{}>", kind.designer_tag()),
            ),
            xml.replace("</MetaDataObject>", "</bad>"),
            format!("{xml}<bad"),
        ] {
            let original = parse_xml(&modified, MAX_DESCRIPTOR_NODES)
                .and_then(|doc| summarize_reference_root(&doc, &id, kind));
            let actual = reference_root_summary(&modified, &id, kind, &mut scratch);
            assert_eq!(actual.ok(), original.ok(), "{modified}");
        }
    }
}
