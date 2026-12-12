//! disable → enable → undo round trips in a temp directory, through the
//! public library API (no TUI).

use std::fs;
use std::path::Path;

use shush_core::config::Config;
use shush_core::fixtures;
use shush_core::metadata::hash::hash_tree;
use shush_core::model::{Format, Plugin, Status};
use shush_core::ops::actions::{Engine, Options};
use shush_core::ops::journal::Action;
use shush_core::ops::manifest::Manifest;
use shush_core::scanner::{self, cache::Cache};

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

// ---- remove (trash) --------------------------------------------------------

use shush_core::ops::trash::{DirTrash, TrashBackend};

fn trash_engine(cfg: &Config, base: &Path) -> Engine {
    Engine::new(cfg, Options::default()).with_trash(Box::new(DirTrash::new(base.join("trash"))))
}

#[test]
fn remove_goes_to_trash_and_undo_restores() {
    let (t, cfg) = setup();
    let engine = trash_engine(&cfg, t.path());
    let original = t.path().join("vst3/Wobble.vst3");
    let hash_before = hash_tree(&original).unwrap();

    let ps = scan(&cfg);
    let plan = engine.plan(Action::Remove, &[find(&ps, "Wobble")]);
    assert_eq!(plan.steps.len(), 1);
    assert!(
        plan.notes.iter().any(|n| n.contains("nothing is deleted")),
        "{plan}"
    );
    assert!(engine.execute(&plan).unwrap().failed.is_none());
    assert!(!original.exists());
    assert!(scan(&cfg).iter().all(|p| p.path != original));
    // The bytes still exist in the trash.
    assert!(fs::read_dir(t.path().join("trash/files")).unwrap().count() == 1);

    let undo = engine.plan_undo().unwrap();
    assert_eq!(undo.steps[0].action, Action::Restore);
    assert!(engine.execute(&undo).unwrap().failed.is_none());
    assert_eq!(hash_tree(&original).unwrap(), hash_before);
}

#[test]
fn removing_a_disabled_plugin_restores_its_manifest_on_undo() {
    let (t, cfg) = setup();
    let engine = trash_engine(&cfg, t.path());
    let ps = scan(&cfg);
    engine
        .execute(&engine.plan(Action::Disable, &[find(&ps, "Wobble")]))
        .unwrap();
    let ps = scan(&cfg);
    let w = find(&ps, "Wobble");
    let id = w.id.clone();
    let report = engine.execute(&engine.plan(Action::Remove, &[w])).unwrap();
    assert!(report.failed.is_none());
    assert!(
        Manifest::load(&cfg.manifest_path())
            .unwrap()
            .get(&id)
            .is_none()
    );
    assert!(!cfg.disabled_dir().join("vst3").join(&id).exists());

    engine.execute(&engine.plan_undo().unwrap()).unwrap();
    assert!(
        Manifest::load(&cfg.manifest_path())
            .unwrap()
            .get(&id)
            .is_some()
    );
    let w = find(&scan(&cfg), "Wobble").clone();
    assert_eq!(w.status, Status::Disabled);
    assert_eq!(w.original_path, t.path().join("vst3/Wobble.vst3"));
    // ...and it can still be enabled afterwards.
    engine.execute(&engine.plan(Action::Enable, &[&w])).unwrap();
    assert!(t.path().join("vst3/Wobble.vst3").exists());
}

#[test]
fn restore_refuses_to_overwrite() {
    let (t, cfg) = setup();
    let engine = trash_engine(&cfg, t.path());
    let ps = scan(&cfg);
    engine
        .execute(&engine.plan(Action::Remove, &[find(&ps, "Wobble")]))
        .unwrap();
    fixtures::vst3_bundle(&t.path().join("vst3"), "Wobble", None).unwrap();
    let undo = engine.plan_undo().unwrap();
    assert!(undo.steps.is_empty());
    assert!(undo.skipped[0].1.contains("already exists"));
}

/// Simulates the macOS Trash: trashing works, restoring is not possible.
struct NoRestore(DirTrash);

impl TrashBackend for NoRestore {
    fn trash(&self, path: &Path) -> anyhow::Result<()> {
        self.0.trash(path)
    }
    fn restore(&self, _: &Path) -> anyhow::Result<()> {
        anyhow::bail!("unsupported")
    }
    fn restore_unsupported(&self) -> Option<&'static str> {
        Some("use Finder")
    }
    fn describe(&self) -> String {
        "test trash".into()
    }
}

#[test]
fn without_restore_support_undo_skips_removals_and_says_so() {
    let (t, cfg) = setup();
    let engine = Engine::new(&cfg, Options::default())
        .with_trash(Box::new(NoRestore(DirTrash::new(t.path().join("trash")))));
    let ps = scan(&cfg);
    let nested = ps.iter().find(|p| p.name == "Nested Synth").unwrap();
    engine
        .execute(&engine.plan(Action::Disable, &[nested]))
        .unwrap();
    let ps = scan(&cfg);
    let plan = engine.plan(Action::Remove, &[find(&ps, "Wobble")]);
    assert!(
        plan.notes.iter().any(|n| n.contains("cannot be undone")),
        "{plan}"
    );
    engine.execute(&plan).unwrap();

    // Undo reverses the disable (the last undoable operation), not the removal.
    let undo = engine.plan_undo().unwrap();
    assert_eq!(undo.steps.len(), 1);
    assert_eq!(undo.steps[0].name, "Nested Synth");
    assert!(undo.notes.iter().any(|n| n.contains("use Finder")));
}

#[test]
fn remove_respects_the_guard() {
    let (t, cfg) = setup();
    let engine = trash_engine(&cfg, t.path());
    let mut p = find(&scan(&cfg), "Wobble").clone();
    let outside = t.path().join("outside");
    fixtures::vst3_bundle(&outside, "Wobble", None).unwrap();
    p.path = outside.join("Wobble.vst3");
    let plan = engine.plan(Action::Remove, &[&p]);
    assert!(plan.steps.is_empty());
    assert!(p.path.exists());
}

#[test]
fn au_vst2_and_mac_bundles_roundtrip() {
    let t = tempfile::tempdir().unwrap();
    fixtures::formats_tree(t.path()).unwrap();
    let cfg = fixtures::config(t.path());
    let engine = Engine::new(&cfg, Options::default());
    let ps = scan(&cfg);
    let targets: Vec<&Plugin> = ps
        .iter()
        .filter(|p| {
            p.format == Format::Au
                || p.format == Format::Vst2
                || p.path.extension().is_some_and(|e| e == "vst3")
        })
        .filter(|p| !p.status.is_broken())
        .collect();
    assert!(targets.len() >= 8, "{}", targets.len());
    let before: Vec<(String, String)> = targets
        .iter()
        .map(|p| (p.path.display().to_string(), hash_tree(&p.path).unwrap()))
        .collect();
    let report = engine
        .execute(&engine.plan(Action::Disable, &targets))
        .unwrap();
    assert!(report.failed.is_none(), "{:?}", report.failed);
    assert_eq!(report.done.len(), targets.len());
    for (path, _) in &before {
        assert!(!Path::new(path).exists(), "{path}");
    }
    engine.execute(&engine.plan_undo().unwrap()).unwrap();
    for (path, hash) in &before {
        assert_eq!(&hash_tree(Path::new(path)).unwrap(), hash, "{path}");
    }
}

/// Records how the engine calls the trash backend.
struct Counting(DirTrash, std::sync::Arc<std::sync::Mutex<Vec<usize>>>);

impl TrashBackend for Counting {
    fn trash(&self, path: &Path) -> anyhow::Result<()> {
        self.1.lock().unwrap().push(1);
        self.0.trash(path)
    }
    fn trash_all(&self, paths: &[&Path]) -> anyhow::Result<()> {
        self.1.lock().unwrap().push(paths.len());
        paths.iter().try_for_each(|p| self.0.trash(p))
    }
    fn restore(&self, original: &Path) -> anyhow::Result<()> {
        self.0.restore(original)
    }
    fn restore_unsupported(&self) -> Option<&'static str> {
        None
    }
    fn describe(&self) -> String {
        "counting trash".into()
    }
}

#[test]
fn removing_several_plugins_trashes_them_in_one_call() {
    let (t, cfg) = setup();
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let engine = Engine::new(&cfg, Options::default()).with_trash(Box::new(Counting(
        DirTrash::new(t.path().join("trash")),
        calls.clone(),
    )));
    let ps = scan(&cfg);
    let targets: Vec<&Plugin> = ps
        .iter()
        .filter(|p| !matches!(p.status, Status::Broken { .. }))
        .take(3)
        .collect();
    assert_eq!(targets.len(), 3);
    let plan = engine.plan(Action::Remove, &targets);
    assert_eq!(plan.steps.len(), 3, "{plan}");
    let report = engine.execute(&plan).unwrap();
    assert!(report.failed.is_none(), "{:?}", report.failed);
    assert_eq!(report.done.len(), 3);
    assert_eq!(
        *calls.lock().unwrap(),
        vec![3],
        "one trash call for the whole batch"
    );
    for p in &targets {
        assert!(!Path::new(&p.path).exists());
    }
    // Undo restores all three as one batch.
    let undo = engine.plan_undo().unwrap();
    assert_eq!(undo.steps.len(), 3, "{undo}");
    assert!(engine.execute(&undo).unwrap().failed.is_none());
    for p in &targets {
        assert!(Path::new(&p.path).exists());
    }
}
