fn main() -> anyhow::Result<()> {
    let cfg = shush::config::Config::load(None)?;
    shush::ui::run(
        cfg,
        Default::default(),
        std::env::var_os("NO_COLOR").is_some(),
    )
}
