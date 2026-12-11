//! End-to-end CLI tests against a fixture tree (never the real plugin folders).

use std::path::Path;

use assert_cmd::Command;
use predicates::prelude::*;
use shush::fixtures;

fn setup() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    fixtures::sample_tree(t.path()).unwrap();
    let cfg = toml::to_string(&fixtures::config(t.path())).unwrap();
    std::fs::write(t.path().join("config.toml"), cfg).unwrap();
    t
}

fn shush(base: &Path) -> Command {
    let mut c = Command::cargo_bin("shush").unwrap();
    c.arg("--config").arg(base.join("config.toml"));
    // Never touch the real trash from tests.
    c.env("SHUSH_TRASH_DIR", base.join("trash"));
    c
}

fn wobble_vst3_id(base: &Path) -> String {
    let out = shush(base)
        .args(["list", "--json", "--format", "vst3", "--query", "wobble"])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 1, "{v}");
    v[0]["id"].as_str().unwrap().to_string()
}

#[test]
fn list_scan_disable_undo() {
    let t = setup();
    let base = t.path();

    shush(base)
        .arg("scan")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "8 plugins (5 VST3, 3 CLAP), 0 disabled, 2 broken",
        ));

    shush(base)
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("Acme Audio").and(predicate::str::contains("broken")));

    let id = wobble_vst3_id(base);

    // Ambiguous name is refused.
    shush(base)
        .args(["disable", "Wobble"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("matches 2 plugins"));

    // Dry run changes nothing.
    shush(base)
        .args(["disable", &id, "--dry-run"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("dry run").and(predicate::str::contains("disable Wobble")),
        );
    assert!(base.join("vst3/Wobble.vst3").exists());

    shush(base).args(["disable", &id]).assert().success();
    assert!(!base.join("vst3/Wobble.vst3").exists());
    shush(base)
        .args(["list", "--query", "status:disabled"])
        .assert()
        .success()
        .stdout(predicate::str::contains(&id));

    shush(base)
        .arg("undo")
        .assert()
        .success()
        .stdout(predicate::str::contains("undo: restore Wobble"));
    assert!(base.join("vst3/Wobble.vst3").exists());

    shush(base)
        .arg("undo")
        .assert()
        .success()
        .stdout(predicate::str::contains("nothing to undo"));
}

#[test]
fn enable_after_disable_by_id_prefix() {
    let t = setup();
    let base = t.path();
    let id = wobble_vst3_id(base);
    shush(base).args(["disable", &id[..6]]).assert().success();
    shush(base).args(["enable", &id[..6]]).assert().success();
    assert!(base.join("vst3/Wobble.vst3").exists());
    // Enabling an active plugin is a no-op with a reason and exit code 2.
    shush(base)
        .args(["enable", &id])
        .assert()
        .code(2)
        .stdout(predicate::str::contains("not disabled"));
}

#[test]
fn bad_config_is_reported() {
    let t = tempfile::tempdir().unwrap();
    std::fs::write(t.path().join("config.toml"), "sort = 5").unwrap();
    shush(t.path())
        .arg("list")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid config file"));
}

#[test]
fn remove_and_undo() {
    let t = setup();
    let base = t.path();
    let id = wobble_vst3_id(base);
    shush(base)
        .args(["delete", &id, "--dry-run"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("→  trash")
                .and(predicate::str::contains("nothing is deleted")),
        );
    assert!(base.join("vst3/Wobble.vst3").exists());
    shush(base).args(["remove", &id]).assert().success();
    assert!(!base.join("vst3/Wobble.vst3").exists());
    assert!(base.join("trash/files").read_dir().unwrap().count() == 1);
    shush(base)
        .arg("undo")
        .assert()
        .success()
        .stdout(predicate::str::contains("restore from trash Wobble"));
    assert!(base.join("vst3/Wobble.vst3").exists());
}
