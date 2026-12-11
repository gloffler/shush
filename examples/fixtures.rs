//! Build a fake plugin tree + config for trying shush safely:
//!
//!     cargo run --example fixtures -- /tmp/shush-demo
//!     SHUSH_CONFIG=/tmp/shush-demo/config.toml cargo run
//!
//! Nothing outside the given directory is scanned or touched.

fn main() -> anyhow::Result<()> {
    let base = std::env::args_os()
        .nth(1)
        .map(std::path::PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("usage: fixtures <empty dir>"))?;
    std::fs::create_dir_all(&base)?;
    let base = base.canonicalize()?;
    shush::fixtures::sample_tree(&base)?;
    shush::fixtures::formats_tree(&base)?;
    let cfg = toml::to_string(&shush::fixtures::config(&base))?;
    std::fs::write(base.join("config.toml"), cfg)?;
    println!("export SHUSH_CONFIG={}", base.join("config.toml").display());
    Ok(())
}
