//! Independent expectations from the periodic attribute native controls.
//! Keep these cases separate from production capability rules.

use serde_json::Value;

type Number = (u32, u32, bool);
type ScalarCase = (&'static str, &'static str, bool, bool, &'static [Number]);

// Mode, period, main filter, Boolean support, exact Number choices (default first).
// Both slice totals are off. Include negative neighbors from the transport tests.
pub const SCALARS: &[ScalarCase] = &[
    ("Independent", "Day", false, true, &[]),
    ("Independent", "Day", true, true, &[(10, 0, false)]),
    ("Independent", "Month", true, true, &[(5, 2, true)]),
    (
        "Independent",
        "Second",
        false,
        true,
        &[(10, 0, false), (15, 0, false), (25, 0, false)],
    ),
    ("RecorderSubordinate", "Day", false, true, &[]),
    (
        "RecorderSubordinate",
        "RecorderPosition",
        false,
        true,
        &[(15, 2, false), (10, 4, true)],
    ),
    ("RecorderSubordinate", "RecorderPosition", true, false, &[]),
    ("Independent", "Month", false, false, &[]),
    ("Independent", "Quarter", true, false, &[]),
    ("Independent", "Year", true, false, &[]),
    ("Independent", "Second", true, false, &[]),
    ("RecorderSubordinate", "Day", true, false, &[]),
    ("RecorderSubordinate", "Month", false, false, &[]),
];

// Each component occurs in an allowed RecorderPosition tuple; their combination does not.
pub const INVALID_NUMBER_TUPLE: Number = (15, 4, false);

pub fn assert_all_kinds(single: &Value, all: &Value) {
    assert_eq!(all["defaultKind"], "resource");
    assert_eq!(all["kindRequired"], true);
    assert!(single.get("requestSchemas").is_none());
    assert!(all.get("requestSchemas").is_none());
    for key in ["owner", "snapshot", "languages", "xmlContext"] {
        assert_eq!(all[key], single[key], "{key}");
    }
    let option = all["kindOptions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|option| option["value"] == "attribute")
        .unwrap();
    assert_eq!(option["writable"], single["writable"]);
    assert_eq!(
        all["availableKinds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|kind| kind == "attribute"),
        single["writable"].as_bool().unwrap()
    );
    let index = usize::try_from(option["typeSet"].as_u64().unwrap()).unwrap();
    let set = &all["typeSets"][index];
    let mut expected = single["capabilities"].clone();
    assert_eq!(expected["fieldCaptions"], all["fieldCaptions"]);
    for key in [
        "kinds",
        "kindOptions",
        "ownerKinds",
        "ownerOptions",
        "fieldCaptions",
    ] {
        expected.as_object_mut().unwrap().remove(key);
    }
    assert_eq!(set["capabilities"], expected);
    let references: Vec<_> = set["referenceIds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| &all["referencesById"][id.as_str().unwrap()])
        .collect();
    assert_eq!(serde_json::json!(references), single["references"]);
}
