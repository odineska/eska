//! Exact journal and sequence members stay fail-closed and never reuse stale target summaries.
use eska_project_core::project::{
    metadata_model::{MetadataKind, MetadataProperty, MetadataValue, ObjectId},
    metadata_workspace::{MemberIssue, MetadataWorkspace, ProjectSession},
};
use std::fs;

#[path = "../../../tests/support/mod.rs"]
mod support;

const ITEM: &str = "<r:Item t:type='r:MDObjectRef'>Document.Invoice</r:Item>";

fn descriptor(kind: &str, name: &str, properties: &str, children: &str) -> String {
    format!(
        "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' xmlns:r='http://v8.1c.ru/8.3/xcf/readable' xmlns:t='http://www.w3.org/2001/XMLSchema-instance' version='2.20'><{kind} uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>{name}</Name>{properties}</Properties><ChildObjects>{children}</ChildObjects></{kind}></MetaDataObject>"
    )
}

fn fixture(rows: &str, declarations: &str) -> support::TestDir {
    let dir = support::TestDir::new();
    fs::write(dir.0.join("eska.toml"), "[project]\ntype='configuration'\n").unwrap();
    for (path, value) in [
        (
            "Configuration.xml",
            descriptor(
                "Configuration",
                "Sample",
                "",
                &format!("<DocumentJournal>Sales</DocumentJournal>{declarations}"),
            ),
        ),
        (
            "DocumentJournals/Sales.xml",
            descriptor(
                "DocumentJournal",
                "Sales",
                &format!("<RegisteredDocuments>{rows}</RegisteredDocuments>"),
                "",
            ),
        ),
        (
            "Documents/Invoice.xml",
            descriptor("Document", "Invoice", "<Comment>original</Comment>", ""),
        ),
    ] {
        let path = dir.0.join("src").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, value).unwrap();
    }
    dir
}

fn journal() -> ObjectId {
    serde_json::from_str(r#""document-journal:Sales""#).unwrap()
}

fn fields(session: &mut ProjectSession) -> Vec<MetadataProperty> {
    document_rows(session, &journal(), "RegisteredDocuments")
}

fn document_rows(session: &mut ProjectSession, id: &ObjectId, name: &str) -> Vec<MetadataProperty> {
    session
        .properties(id)
        .unwrap()
        .into_iter()
        .find_map(|field| match field.property.value {
            MetadataValue::Record(rows) if field.property.key.name == name => Some(rows),
            _ => None,
        })
        .unwrap()
}

fn members(
    session: &mut ProjectSession,
    fields: &[MetadataProperty],
) -> Vec<(Option<usize>, String, Result<String, MemberIssue>)> {
    let mut result = Vec::new();
    session.list_members(&journal(), fields, None, |member| {
        assert_eq!(member.kind, MetadataKind::Document);
        result.push((
            member.index,
            member.name.to_owned(),
            member.path.map(|path| {
                assert_eq!(path.len(), 1);
                path[0].metadata.name().to_owned()
            }),
        ));
    });
    result
}

#[test]
fn journal_members_require_exact_item_shape_qname_and_document_path() {
    for raw in [
        "<r:Item>Document.Invoice</r:Item>",
        "<r:Item t:type='r:MDObjectRef' extra='1'>Document.Invoice</r:Item>",
        "<r:Item t:type='r:Other'>Document.Invoice</r:Item>",
        "<r:Item xmlns:r='urn:foreign' t:type='r:MDObjectRef'>Document.Invoice</r:Item>",
        "<r:Item xmlns:f='urn:foreign' t:type='f:MDObjectRef'>Document.Invoice</r:Item>",
        "<r:Item t:type=' r:MDObjectRef '>Document.Invoice</r:Item>",
        "<r:Item xmlns='http://v8.1c.ru/8.3/xcf/readable' t:type='MDObjectRef'>Document.Invoice</r:Item>",
        "<r:Item xmlns:f='urn:foreign' f:type='r:MDObjectRef'>Document.Invoice</r:Item>",
        "<r:Object t:type='r:MDObjectRef'>Document.Invoice</r:Object>",
        "<Item t:type='r:MDObjectRef'>Document.Invoice</Item>",
        "<r:Item t:type='r:MDObjectRef'>Catalog.Invoice</r:Item>",
        "<r:Item t:type='r:MDObjectRef'>Document.Invoice.Attribute.Code</r:Item>",
        "<r:Item t:type='r:MDObjectRef'>document.Invoice</r:Item>",
        "<r:Item t:type='r:MDObjectRef'> Document.Invoice </r:Item>",
        "<r:Item t:type='r:MDObjectRef'>Document.Invoice/Other</r:Item>",
        "<r:Item t:type='r:MDObjectRef'><r:Nested>Document.Invoice</r:Nested></r:Item>",
        "<Wrapper><r:Item t:type='r:MDObjectRef'>Document.Invoice</r:Item></Wrapper>",
    ] {
        let dir = fixture(raw, "<Document>Invoice</Document>");
        let mut workspace = MetadataWorkspace::open(&dir.0, &[], false).unwrap();
        let scope = workspace.projects()[0].scope().clone();
        let session = workspace.project_mut(&scope).unwrap();
        let rows = fields(session);
        assert!(members(session, &rows).is_empty(), "{raw}");
    }
}

#[test]
fn duplicate_and_case_colliding_rows_stay_raw() {
    for rows in [
        ITEM.repeat(2),
        format!("{ITEM}<r:Item t:type='r:MDObjectRef'>Document.invoice</r:Item>"),
    ] {
        let dir = fixture(&rows, "<Document>Invoice</Document>");
        let mut workspace = MetadataWorkspace::open(&dir.0, &[], false).unwrap();
        let scope = workspace.projects()[0].scope().clone();
        let session = workspace.project_mut(&scope).unwrap();
        let rows = fields(session);
        assert_eq!(members(session, &rows), []);
    }
}

#[test]
fn missing_undeclared_wrong_and_colliding_targets_are_not_resolved() {
    for (declarations, replacement, expected) in [
        (
            "",
            Some(descriptor("Document", "Invoice", "", "")),
            MemberIssue::Missing,
        ),
        ("<Document>Invoice</Document>", None, MemberIssue::Missing),
        (
            "<Document>Invoice</Document>",
            Some(descriptor("Document", "Other", "", "")),
            MemberIssue::Unavailable,
        ),
        (
            "<Document>Invoice</Document>",
            Some(descriptor("Catalog", "Invoice", "", "")),
            MemberIssue::Unavailable,
        ),
        (
            "<Document>Invoice</Document>",
            Some("<broken".into()),
            MemberIssue::Unavailable,
        ),
        (
            "<Document tag='x'>Invoice</Document>",
            Some(descriptor("Document", "Invoice", "", "")),
            MemberIssue::Unavailable,
        ),
        (
            "<Document>Invoice</Document><Document>Invoice</Document>",
            Some(descriptor("Document", "Invoice", "", "")),
            MemberIssue::Unavailable,
        ),
        (
            "<Document>Invoice</Document><Document>invoice</Document>",
            Some(descriptor("Document", "Invoice", "", "")),
            MemberIssue::Unavailable,
        ),
    ] {
        let dir = fixture(ITEM, declarations);
        let target = dir.0.join("src/Documents/Invoice.xml");
        match replacement {
            Some(xml) => fs::write(target, xml).unwrap(),
            None => fs::remove_file(target).unwrap(),
        }
        let mut workspace = MetadataWorkspace::open(&dir.0, &[], false).unwrap();
        let scope = workspace.projects()[0].scope().clone();
        let session = workspace.project_mut(&scope).unwrap();
        let rows = fields(session);
        assert_eq!(
            members(session, &rows),
            vec![(Some(0), "Invoice".into(), Err(expected))],
            "{declarations}"
        );
    }
}

#[test]
fn live_session_rejects_changed_and_deleted_previously_resolved_targets() {
    for delete in [false, true] {
        let dir = fixture(ITEM, "<Document>Invoice</Document>");
        let mut workspace = MetadataWorkspace::open(&dir.0, &[], false).unwrap();
        let scope = workspace.projects()[0].scope().clone();
        let session = workspace.project_mut(&scope).unwrap();
        let rows = fields(session);
        assert_eq!(
            members(session, &rows),
            vec![(Some(0), "Invoice".into(), Ok("Invoice".into()))]
        );
        let target = dir.0.join("src/Documents/Invoice.xml");
        if delete {
            fs::remove_file(target).unwrap();
        } else {
            fs::write(
                target,
                descriptor(
                    "Document",
                    "Invoice",
                    "<Comment>changed without event</Comment>",
                    "",
                ),
            )
            .unwrap();
        }
        assert_eq!(
            members(session, &rows),
            vec![(Some(0), "Invoice".into(), Err(MemberIssue::Unavailable))]
        );
    }
}

#[test]
fn extension_journal_rows_remain_raw_even_with_local_document_targets() {
    let dir = fixture(ITEM, "<Document>Invoice</Document>");
    fs::write(dir.0.join("eska.toml"), "[project]\ntype='extension'\n").unwrap();
    let path = dir.0.join("src/Configuration.xml");
    let xml = fs::read_to_string(&path).unwrap().replace(
        "</Properties>",
        "<ConfigurationExtensionPurpose>Patch</ConfigurationExtensionPurpose></Properties>",
    );
    fs::write(path, xml).unwrap();
    let mut workspace = MetadataWorkspace::open(&dir.0, &[], false).unwrap();
    let scope = workspace.projects()[0].scope().clone();
    let session = workspace.project_mut(&scope).unwrap();
    let rows = fields(session);
    assert_eq!(members(session, &rows), []);
}

#[test]
fn readable_alias_resolves_at_original_index_without_case_fallback() {
    let rows = "<Ignored>opaque</Ignored><r:Item xmlns:a='http://v8.1c.ru/8.3/xcf/readable' t:type='a:MDObjectRef'>Document.Invoice</r:Item><r:Item t:type='r:MDObjectRef'>Document.Missing</r:Item>";
    let dir = fixture(
        rows,
        "<Document>Invoice</Document><Document>missing</Document>",
    );
    let mut workspace = MetadataWorkspace::open(&dir.0, &[], false).unwrap();
    let scope = workspace.projects()[0].scope().clone();
    let session = workspace.project_mut(&scope).unwrap();
    let rows = fields(session);
    assert_eq!(
        members(session, &rows),
        vec![
            (Some(1), "Invoice".into(), Ok("Invoice".into())),
            (Some(2), "Missing".into(), Err(MemberIssue::Missing)),
        ]
    );
}

#[test]
fn journal_reuses_only_live_summaries_without_evicting_other_descriptors() {
    use eska_project_core::project::metadata_workspace::CacheLimits;
    let dir = fixture(ITEM, "<Document>Invoice</Document>");
    let mut workspace = MetadataWorkspace::open(&dir.0, &[], false).unwrap();
    let scope = workspace.projects()[0].scope().clone();
    let session = workspace.project_mut(&scope).unwrap();
    let rows = fields(session);
    // Root and journal fill the descriptor budget even before resolving one row.
    session.set_cache_limits(CacheLimits {
        descriptors: 2,
        ..CacheLimits::default()
    });
    let before = session.cache_stats();
    let reads = session.source_io_stats().xml_reads;
    let expected = members(session, &rows);
    assert_eq!(expected[0].2.as_deref(), Ok("Invoice"));
    assert_eq!(session.cache_stats().parses, before.parses + 1);
    assert_eq!(session.source_io_stats().xml_reads - reads, 3);
    assert_eq!(members(session, &rows), expected);
    assert_eq!(session.cache_stats().parses, before.parses + 1);
    assert_eq!(session.cache_stats().evictions, before.evictions);
    assert_eq!(session.source_io_stats().xml_reads - reads, 5);

    let target = serde_json::from_str(r#""document:Invoice""#).unwrap();
    session.properties(&target).unwrap();
    let loaded = session.cache_stats().parses;
    assert_eq!(members(session, &rows), expected);
    assert_eq!(session.cache_stats().parses, loaded);
    // Replace the target with different bytes of the same length, without a file event.
    let file = dir.0.join("src/Documents/Invoice.xml");
    let original = fs::read_to_string(&file).unwrap();
    fs::write(&file, original.replace("original", "modified")).unwrap();
    assert_eq!(members(session, &rows)[0].2, Err(MemberIssue::Unavailable));
    session
        .changed_paths(&["Documents/Invoice.xml".into()])
        .unwrap();
    assert_eq!(members(session, &rows), expected);
    let parsed = session.cache_stats().parses;
    session.set_cache_limits(CacheLimits {
        descriptors: 0,
        source_bytes: 0,
    });
    assert_eq!(members(session, &rows), expected);
    assert_eq!(session.cache_stats().parses, parsed + 2);
    assert_eq!(session.cache_stats().descriptors, 0);
}

#[test]
fn sequences_and_journal_keep_document_summaries_scoped_to_each_owner() {
    use eska_project_core::project::metadata_workspace::CacheLimits;

    let dir = fixture(
        ITEM,
        "<Document>Invoice</Document><Document>Receipt</Document><Sequence>First</Sequence><Sequence>Second</Sequence>",
    );
    fs::create_dir_all(dir.0.join("src/Sequences")).unwrap();
    for (name, target) in [("First", "Invoice"), ("Second", "Receipt")] {
        fs::write(
            dir.0.join(format!("src/Sequences/{name}.xml")),
            descriptor(
                "Sequence",
                name,
                &format!(
                    "<Documents><r:Item t:type='r:MDObjectRef'>Document.{target}</r:Item></Documents>"
                ),
                "",
            ),
        )
        .unwrap();
    }
    fs::write(
        dir.0.join("src/Documents/Receipt.xml"),
        descriptor("Document", "Receipt", "<Comment>original</Comment>", ""),
    )
    .unwrap();
    let mut workspace = MetadataWorkspace::open(&dir.0, &[], false).unwrap();
    let scope = workspace.projects()[0].scope().clone();
    let session = workspace.project_mut(&scope).unwrap();
    let first: ObjectId = serde_json::from_str(r#""sequence:First""#).unwrap();
    let second: ObjectId = serde_json::from_str(r#""sequence:Second""#).unwrap();
    let owners = [journal(), first, second];
    // Retain the root and all owners, leaving no descriptor slot for targets.
    session.set_cache_limits(CacheLimits {
        descriptors: 4,
        ..CacheLimits::default()
    });
    let rows = [
        fields(session),
        document_rows(session, &owners[1], "Documents"),
        document_rows(session, &owners[2], "Documents"),
    ];
    let resolve = |session: &mut ProjectSession, index: usize| {
        let mut result = Vec::new();
        session.list_members(&owners[index], &rows[index], None, |member| {
            assert_eq!(member.index, Some(0));
            result.push(member.path.map(|path| path[0].metadata.clone()));
        });
        assert_eq!(result.len(), 1);
        result.pop().unwrap()
    };
    let invoice = resolve(session, 0).unwrap();
    assert_eq!(invoice.name(), "Invoice");
    assert_eq!(resolve(session, 1).unwrap(), invoice);
    let receipt = resolve(session, 2).unwrap();
    assert_eq!(receipt.name(), "Receipt");
    let warm = session.cache_stats();
    assert_eq!(resolve(session, 2).unwrap(), receipt);
    assert_eq!(resolve(session, 0).unwrap(), invoice);
    assert_eq!(resolve(session, 1).unwrap(), invoice);
    assert_eq!(session.cache_stats().parses, warm.parses);
    assert_eq!(session.cache_stats().evictions, warm.evictions);

    session
        .changed_paths(&["Sequences/First.xml".into()])
        .unwrap();
    let refreshed = session.cache_stats().parses;
    assert_eq!(resolve(session, 0).unwrap(), invoice);
    assert_eq!(resolve(session, 2).unwrap(), receipt);
    assert_eq!(session.cache_stats().parses, refreshed);
    assert_eq!(resolve(session, 1).unwrap(), invoice);

    // A mismatch invalidates the shared fingerprint. The next owner must
    // revalidate the new bytes instead of using its own old row summary.
    let file = dir.0.join("src/Documents/Invoice.xml");
    let modified = fs::metadata(&file).unwrap().modified().unwrap();
    let original = fs::read_to_string(&file).unwrap();
    let uuid = "22222222-2222-4222-8222-222222222222";
    let changed = original.replace(invoice.uuid(), uuid);
    assert_eq!(original.len(), changed.len());
    fs::write(&file, changed).unwrap();
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert_eq!(resolve(session, 0), Err(MemberIssue::Unavailable));
    assert_eq!(resolve(session, 1).unwrap().uuid(), uuid);
    assert_eq!(resolve(session, 0).unwrap().uuid(), uuid);
    assert_eq!(resolve(session, 2).unwrap(), receipt);

    fs::write(file, original).unwrap();
    session
        .changed_paths(&["Documents/Invoice.xml".into()])
        .unwrap();
    assert_eq!(resolve(session, 1).unwrap(), invoice);
    assert_eq!(resolve(session, 0).unwrap(), invoice);
}
