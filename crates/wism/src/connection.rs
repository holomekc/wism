//! Loading the catalog; shared by `run` and `detect`.

use wism_model::catalog::Catalog;

/// Loads and checks the catalog and the language.
pub fn load_catalog(path: &std::path::Path, language: &str) -> anyhow::Result<Catalog> {
    use anyhow::Context;
    let json = std::fs::read_to_string(path)
        .with_context(|| format!("reading the catalog {}", path.display()))?;
    let catalog = Catalog::from_json(&json).context("loading the catalog")?;
    anyhow::ensure!(
        catalog.languages().contains(&language),
        "the catalog has no language {language:?}; available: {}",
        catalog.languages().join(", ")
    );
    Ok(catalog)
}
