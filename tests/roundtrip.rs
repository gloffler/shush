//! disable → enable → undo round trips in a temp directory, through the
//! public library API (no TUI).

use std::fs;
use std::path::Path;

use shush::config::Config;
use shush::fixtures;
use shush::metadata::hash::hash_tree;
use shush::model::{Format, Plugin, Status};
use shush::ops::actions::{Engine, Options};
use shush::ops::journal::Action;
use shush::ops::manifest::Manifest;
use shush::scanner::{self, cache::Cache};

fn scan(cfg: &Config) -> Vec<Plugin> {
    let r = scanner::scan(cfg, &Cache::default(), &|_| {});
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    r.plugins
}

fn find<'a>(ps: &'a [Plugin], name: &str) -> &'a Plugin {
    ps.iter()
        .find(|p| p.name == name && p.format == Format::Vst3)
        .unwrap_or_else(|| panic!("{name} missing"))
}

fn setup() -> (tempfile::TempDir, Config) {
    let t = tempfile::tempdir().unwrap();
    fixtures::sample_tree(t.path()).unwrap();
    let cfg = fixtures::config(t.path());
    (t, cfg)
}

fn roundtrip(force_copy: bool) {
    let (t, cfg) = setup();
    let engine = Engine::new(
        &cfg,
        Options {
            force_copy,
            ..Options::default()
        },
    );
    let original = t.path().join("vst3/Wobble.vst3");
    let hash_before = hash_tree(&original).unwrap();

    // Disable.
    let ps = scan(&cfg);
    let w = find(&ps, "Wobble");
    let id = w.id.clone();
    let plan = engine.plan(Action::Disable, &[w]);
    assert_eq!(plan.steps.len(), 1);
    let report = engine.execute(&plan).unwrap();
    assert!(report.failed.is_none(), "{:?}", report.failed);
    assert!(!original.exists());

    let ps = scan(&cfg);
    let w = find(&ps, "Wobble");
    assert_eq!(w.status, Status::Disabled);
    assert_eq!(w.id, id, "id is stable while disabled");
    assert_eq!(w.original_path, original);
    assert!(w.path.starts_with(cfg.disabled_dir()));
    assert_eq!(hash_tree(&w.path).unwrap(), hash_before);
    assert!(
        Manifest::load(&cfg.manifest_path())
            .unwrap()
            .get(&id)
            .is_some()
    );

    // Enable.
    let plan = engine.plan(Action::Enable, &[w]);
    assert_eq!(plan.steps.len(), 1, "{plan}");
    assert!(engine.execute(&plan).unwrap().failed.is_none());
    assert_eq!(hash_tree(&original).unwrap(), hash_before);
    assert!(
        Manifest::load(&cfg.manifest_path())
            .unwrap()
            .get(&id)
            .is_none()
    );
    assert!(!cfg.disabled_dir().join("vst3").join(&id).exists());
    assert_eq!(find(&scan(&cfg), "Wobble").status, Status::Active);

    // Undo the enable → disabled again.
    let undo = engine.plan_undo().unwrap();
    assert_eq!(undo.steps.len(), 1);
    assert_eq!(undo.steps[0].action, Action::Disable);
    assert!(engine.execute(&undo).unwrap().failed.is_none());
    assert!(!original.exists());
    assert_eq!(find(&scan(&cfg), "Wobble").status, Status::Disabled);

    // Undo the disable → back where we started.
    let undo = engine.plan_undo().unwrap();
    assert_eq!(undo.steps[0].action, Action::Enable);
    assert!(engine.execute(&undo).unwrap().failed.is_none());
    assert_eq!(hash_tree(&original).unwrap(), hash_before);
    assert_eq!(find(&scan(&cfg), "Wobble").status, Status::Active);

    // Nothing left to undo.
    assert!(engine.plan_undo().unwrap().is_empty());
    // Journal is append-only: 4 entries, two of them undo entries.
    let entries = engine.journal().read().unwrap();
    assert_eq!(entries.len(), 4);
    assert_eq!(entries.iter().filter(|e| e.undoes.is_some()).count(), 2);
}

#[test]
fn roundtrip_rename() {
    roundtrip(false);
}

#[test]
fn roundtrip_copy_verify_remove() {
    roundtrip(true);
}

#[test]
fn batch_disable_is_undone_as_one_operation() {
    let (_t, cfg) = setup();
    let engine = Engine::new(&cfg, Options::default());
    let ps = scan(&cfg);
    let active: Vec<&Plugin> = ps.iter().filter(|p| p.status == Status::Active).collect();
    let n = active.len();
    assert!(n >= 4);
    let report = engine
        .execute(&engine.plan(Action::Disable, &active))
        .unwrap();
    assert_eq!(report.done.len(), n);
    assert!(scan(&cfg).iter().all(|p| p.status != Status::Active));

    let undo = engine.plan_undo().unwrap();
    assert_eq!(undo.steps.len(), n);
    engine.execute(&undo).unwrap();
    assert_eq!(
        scan(&cfg)
            .iter()
            .filter(|p| p.status == Status::Active)
            .count(),
        n
    );
}

#[test]
fn dry_run_touches_nothing() {
    let (t, cfg) = setup();
    let engine = Engine::new(
        &cfg,
        Options {
            dry_run: true,
            ..Options::default()
        },
    );
    let ps = scan(&cfg);
    let plan = engine.plan(Action::Disable, &[find(&ps, "Wobble")]);
    assert_eq!(plan.steps.len(), 1);
    let report = engine.execute(&plan).unwrap();
    assert!(report.dry_run && report.done.is_empty());
    assert!(t.path().join("vst3/Wobble.vst3").exists());
    assert!(!cfg.journal_path().exists());
    assert!(!cfg.manifest_path().exists());
}

#[test]
fn plan_skips_invalid_requests_with_reasons() {
    let (t, cfg) = setup();
    let engine = Engine::new(&cfg, Options::default());
    let ps = scan(&cfg);
    let w = find(&ps, "Wobble");

    // Enabling an active plugin is skipped.
    let plan = engine.plan(Action::Enable, &[w]);
    assert!(plan.steps.is_empty());
    assert!(plan.skipped[0].1.contains("not disabled"));

    // Something already at the original location blocks enable.
    engine.execute(&engine.plan(Action::Disable, &[w])).unwrap();
    fs::create_dir_all(t.path().join("vst3/Wobble.vst3")).unwrap();
    let ps = scan(&cfg);
    let disabled = ps
        .iter()
        .find(|p| p.name == "Wobble" && p.format == Format::Vst3 && p.status == Status::Disabled)
        .unwrap();
    let plan = engine.plan(Action::Enable, &[disabled]);
    assert!(plan.steps.is_empty());
    assert!(plan.skipped[0].1.contains("already exists"), "{plan}");
}

#[test]
fn plugins_outside_roots_are_refused() {
    let (t, cfg) = setup();
    let engine = Engine::new(&cfg, Options::default());
    let mut p = find(&scan(&cfg), "Wobble").clone();
    let outside = t.path().join("outside");
    fixtures::vst3_bundle(&outside, "Wobble", None).unwrap();
    p.path = outside.join("Wobble.vst3");
    p.original_path = p.path.clone();
    let plan = engine.plan(Action::Disable, &[&p]);
    assert!(plan.steps.is_empty());
    assert!(plan.skipped[0].1.contains("outside"), "{plan}");
    assert!(Path::new(&p.path).exists());
}
