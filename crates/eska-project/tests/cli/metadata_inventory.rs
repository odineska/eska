use std::collections::BTreeSet;

use super::{TestDir, command, fs, success};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Inventory {
    base_kinds: BTreeSet<String>,
    profiles: Vec<Profile>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    xml_version: String,
    additional_kinds: BTreeSet<String>,
    not_in_eska_schema: BTreeSet<String>,
}

#[test]
fn metadata_inventory_tracks_observed_native_root_kinds_by_profile() {
    // The pinned fixture is a lower bound from native exports, not a write-coverage score.
    let inventory: Inventory = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/metadata/top-level-kinds.json"
    ))
    .unwrap();
    let stand = TestDir::new();
    let root = stand.0.join("src");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    for profile in inventory.profiles {
        let version = profile.xml_version;
        fs::write(root.join("Configuration.xml"), format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects/></Configuration></MetaDataObject>")).unwrap();
        let reply = success(
            &command(&stand.0, "ru")
                .args(["metadata", "object-schema", "--format", "json"])
                .output()
                .unwrap(),
        );
        let schema: BTreeSet<_> = reply["result"]["kindOptions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|option| option["value"].as_str().unwrap().to_owned())
            .collect();
        let observed: BTreeSet<_> = inventory
            .base_kinds
            .union(&profile.additional_kinds)
            .cloned()
            .collect();
        let missing: BTreeSet<_> = observed.difference(&schema).cloned().collect();
        assert_eq!(missing, profile.not_in_eska_schema, "XML {version}");
        assert!(
            schema.is_subset(&observed),
            "Check the profile before advertising additional root kinds for XML {version}: {:?}",
            schema.difference(&observed).collect::<Vec<_>>()
        );
    }
}
