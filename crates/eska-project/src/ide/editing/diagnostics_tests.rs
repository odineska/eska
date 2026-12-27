use super::*;
use crate::ide::{API_MINOR, editing};
use eska_project_core::project::{
    designer_source::SourceIoStats,
    metadata_edit::{EditError, snapshot},
    metadata_model::ProjectScope,
    metadata_workspace::{MetadataWorkspace, ProjectSession},
};
use std::fs;

#[path = "../../../../../tests/fixtures/property-discovery/mod.rs"]
mod sample;

fn request(snapshot: &str, occurrence: usize, name: &str) -> ChangeRequest {
    serde_json::from_value(json!({
        "objectId":"document:Sale/attribute:Target","snapshot":snapshot,
        "contextSnapshot":"PRIVATE_CONTEXT",
        "path":[{"key":{"namespace":MD,"name":"Type"},"occurrence":0},
                {"key":{"namespace":CORE,"name":"Type"},"occurrence":occurrence}],
        "change":{"kind":"dataType","key":{
            "namespace":"http://www.w3.org/2001/XMLSchema","name":name
        }}
    }))
    .unwrap()
}

fn io_delta(before: SourceIoStats, project: &ProjectSession) -> [u64; 6] {
    let after = project.source_io_stats();
    [
        after.xml_reads - before.xml_reads,
        after.xml_bytes - before.xml_bytes,
        after.directory_reads - before.directory_reads,
        after.root_parses - before.root_parses,
        after.path_checks - before.path_checks,
        after.metadata_checks - before.metadata_checks,
    ]
}

#[test]
fn diagnostics_cost_no_more_source_io_than_the_same_warm_noop() {
    let stand = sample::fixture();
    let service = stand.0.join(".eska/metadata");
    fs::create_dir_all(&service).unwrap();
    fs::write(service.join("write.lock"), []).unwrap();
    let original = sample::files(&stand.0);
    let mut workspace = MetadataWorkspace::open(&stand.0, &[], false).unwrap();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let id = request("", 1, "boolean").object_id;
    let token = project.property_editing(&id).unwrap().properties.snapshot;
    let noop = request(&token, 1, "boolean");
    let before = project.source_io_stats();
    let result = project
        .preview_property(&id, &token, None, &noop.path, &noop.change)
        .unwrap();
    assert!(result.is_empty());
    let baseline = io_delta(before, project);
    // Main source and its support check, plus the root for declared ownership.
    let size = |name| fs::metadata(stand.0.join("src").join(name)).unwrap().len();
    assert_eq!(
        baseline[..4],
        [
            3,
            2 * size("Documents/Sale.xml") + size("Configuration.xml"),
            0,
            0
        ]
    );
    for (change, reason) in [
        (request(&token, 0, "PRIVATE_KEY"), "unsupported_type_key"),
        (request(&token, 0, "boolean"), "duplicate_type_key"),
        (
            request(&"0".repeat(64), 1, "boolean"),
            "source_snapshot_mismatch",
        ),
    ] {
        let start = project.source_io_stats();
        let error = editing::preview(project, &change, API_MINOR).unwrap_err();
        assert_eq!(error["data"]["details"]["reason"], reason);
        assert_eq!(io_delta(start, project), baseline);
        assert!(!error.to_string().contains("PRIVATE_"));
        let before_apply = project.source_io_stats();
        assert_eq!(
            editing::update(project, &change, API_MINOR).unwrap_err(),
            error
        );
        assert_eq!(io_delta(before_apply, project), baseline);
    }
    assert_eq!(sample::files(&stand.0), original);
}

#[test]
fn formatting_after_an_external_change_keeps_the_compared_buffer() {
    let stand = sample::fixture();
    let path = stand.0.join("src/Documents/Sale.xml");
    let a = fs::read_to_string(&path).unwrap();
    let b = a.replace("Demo", "PRIVATE_SOURCE");
    assert_ne!(snapshot(&a), snapshot(&b));
    let mut workspace = MetadataWorkspace::open(&stand.0, &[], false).unwrap();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let input = request(&snapshot(&b), 0, "PRIVATE_KEY");
    let error = project
        .preview_property_detailed(
            &input.object_id,
            &input.snapshot,
            None,
            &input.path,
            &input.change,
        )
        .unwrap_err();
    let before = project.source_io_stats();
    fs::write(&path, &b).unwrap();
    fs::remove_file(&path).unwrap();
    let response = present(&input, error, API_MINOR);
    let encoded = response.to_string();
    assert!(!encoded.contains("PRIVATE_"));
    assert_eq!(
        response["data"],
        json!({"kind":"property_conflict","details":{
            "reason":"source_snapshot_mismatch","objectId":input.object_id,"path":input.path,
            "expectedSnapshot":snapshot(&b),"actualSnapshot":snapshot(&a)
        }})
    );
    assert_eq!(io_delta(before, project), [0; 6]);
}

#[test]
fn only_safe_snapshot_metadata_and_complete_addresses_are_serialized() {
    let mut input = request(&"1".repeat(64), 0, "PRIVATE_KEY");
    input.change = PropertyChange::Text {
        value: "<private>PRIVATE_VALUE</private>".into(),
    };
    input.path = serde_json::from_value(json!([
        {"key":{"namespace":MD,"name":"Type"},"occurrence":0},
        {"key":{"namespace":CORE,"name":"NumberQualifiers"},"occurrence":0},
        {"key":{"namespace":CORE,"name":"FractionDigits"},"occurrence":0}
    ]))
    .unwrap();
    let conflict = |input: &ChangeRequest, actual: &str| {
        let reason = PropertyDiagnostic::SourceSnapshotMismatch {
            actual: actual.to_owned(),
        };
        present(input, PropertyFailure::Diagnosed(reason), API_MINOR)["data"]["details"].take()
    };
    let digest = "a".repeat(64);
    let full = conflict(&input, &digest);
    assert_eq!(full["path"], json!(input.path));
    assert!(!full.to_string().contains("PRIVATE_"));
    assert_eq!(conflict(&input, "PRIVATE_SOURCE"), json!({}));
    input.path[2].key.namespace = Some("PRIVATE_PATH".repeat(4096));
    let redacted = conflict(&input, &digest);
    assert!(redacted.get("path").is_none());
    assert!(!redacted.to_string().contains("PRIVATE_"));
    input.path = vec![input.path[0].clone(); 65];
    assert_eq!(conflict(&input, &digest), redacted);
    input.object_id =
        serde_json::from_value(json!(format!("document:{}", "a".repeat(513)))).unwrap();
    assert_eq!(conflict(&input, &digest), json!({}));
}

#[test]
fn ordinary_planner_errors_have_no_inferred_cause_even_with_type_input() {
    let input = request(&"0".repeat(64), 0, "PRIVATE_KEY");
    for minor in [59, 116, 133, 134, 135, API_MINOR] {
        for (error, kind) in [
            (EditError::Conflict, "property_conflict"),
            (EditError::InvalidValue, "property_invalid"),
            (EditError::RecoveryRequired, "property_recovery_required"),
            (EditError::Busy, "property_edit_busy"),
        ] {
            assert_eq!(
                present(&input, error.into(), minor),
                domain(kind, json!({}))
            );
        }
        let related = PropertyEditError::Related {
            object_id: input.object_id.clone(),
            name: "Target".into(),
            error: EditError::IncompatibleProperty(input.path[0].key.clone()),
        };
        assert_eq!(
            present(&input, related.into(), minor),
            domain(
                "property_dependency",
                json!({
                    "property":input.path[0].key,"reason":"incompatible_type",
                    "objectId":input.object_id,"objectName":"Target"
                })
            )
        );
        if minor < PROPERTY_DIAGNOSTICS_MINOR {
            let duplicate = PropertyFailure::Diagnosed(PropertyDiagnostic::DuplicateTypeKey);
            assert_eq!(
                present(&input, duplicate, minor),
                domain("property_invalid", json!({}))
            );
        }
    }
}
