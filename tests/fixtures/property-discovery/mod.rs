//! One small Designer export shared by CLI, Tools and RPC. The client only sees JSON.
use crate::support::TestDir;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn fixture() -> TestDir {
    let stand = TestDir::new();
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    let src = stand.0.join("src");
    for (path, data) in [
        ("Ext/ParentConfigurations.bin", "{6,0,0,0,0,0}"),
        ("Configuration.xml", include_str!("Configuration.xml")),
        ("Documents/Sale.xml", include_str!("Sale.xml")),
        ("AccumulationRegisters/Stock.xml", include_str!("Stock.xml")),
        ("Languages/English.xml", include_str!("English.xml")),
        ("Languages/Russian.xml", include_str!("Russian.xml")),
    ] {
        let target = src.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, data).unwrap();
    }
    stand
}

/// Capture added files as well as byte changes, so discovery and preview cannot quietly write caches.
pub fn files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn visit(root: &Path, directory: &Path, result: &mut Vec<(PathBuf, Vec<u8>)>) {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                visit(root, &path, result);
            } else {
                result.push((
                    path.strip_prefix(root).unwrap().into(),
                    fs::read(path).unwrap(),
                ));
            }
        }
    }
    let mut result = Vec::new();
    visit(root, root, &mut result);
    result.sort();
    result
}
