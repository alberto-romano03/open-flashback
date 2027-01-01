//! Guards the dependency direction described in `docs/ARCHITECTURE.md`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// Each crate folder and the workspace crates it may depend on.
const ALLOWED: &[(&str, &[&str])] = &[
    ("ports", &[]),
    ("core", &["flashback-ports"]),
    ("adapters", &["flashback-ports"]),
    ("platform-android", &["flashback-ports"]),
    ("platform-ios", &["flashback-ports"]),
    ("platform-windows", &["flashback-ports"]),
    ("ui", &["flashback-core"]),
    (
        "app-android",
        &[
            "flashback-adapters",
            "flashback-core",
            "flashback-platform-android",
            "flashback-ports",
            "flashback-ui",
        ],
    ),
    (
        "app-ios",
        &[
            "flashback-adapters",
            "flashback-core",
            "flashback-platform-ios",
            "flashback-ports",
            "flashback-ui",
        ],
    ),
    (
        "app-desktop",
        &[
            "flashback-adapters",
            "flashback-core",
            "flashback-platform-windows",
            "flashback-ports",
            "flashback-ui",
        ],
    ),
];

#[test]
fn crates_only_depend_in_the_allowed_direction() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let found: BTreeSet<String> = fs::read_dir(crates)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    let listed: BTreeSet<String> = ALLOWED.iter().map(|(dir, _)| (*dir).to_owned()).collect();
    assert_eq!(found, listed, "every crate needs a rule in this test");

    for (dir, allowed) in ALLOWED {
        let manifest = fs::read_to_string(crates.join(dir).join("Cargo.toml")).unwrap();
        for line in manifest
            .lines()
            .filter(|line| line.starts_with("flashback-"))
        {
            let dependency = line.split(['.', ' ', '=']).next().unwrap();
            assert!(
                allowed.contains(&dependency),
                "{dir} must not depend on {dependency}"
            );
        }
    }
}
