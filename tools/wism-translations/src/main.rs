//! `wism-translations [--root <repository>] [--check]`
//!
//! Extends `data/translation-keys.json` and writes `custom_components/wism/translations/*.json`
//! from `data/catalog.json`; `--check` only reports files that are not up to date.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Parser;
use serde_json::Value;
use wism_bridge::translation::Registry;
use wism_model::catalog::CatalogData;
use wism_translations::{Input, generate};

#[derive(Parser)]
#[command(about = "Generates the translation files of the Home Assistant integration")]
struct Args {
    /// The repository.
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// Write nothing; fail if a file is not up to date.
    #[arg(long)]
    check: bool,
}

fn main() -> Result<ExitCode> {
    let args = Args::parse();
    let catalog_path = args.root.join("data/catalog.json");
    let registry_path = args.root.join("data/translation-keys.json");
    let integration = args.root.join("custom_components/wism");
    let translations = integration.join("translations");

    let catalog: CatalogData = serde_json::from_str(&read(&catalog_path)?)
        .with_context(|| format!("parsing {}", catalog_path.display()))?;
    let registry = if registry_path.exists() {
        Registry::from_json(&read(&registry_path)?)
            .with_context(|| format!("parsing {}", registry_path.display()))?
    } else {
        Registry::default()
    };
    let strings = json(&integration.join("strings.json"))?;
    let mut existing = BTreeMap::new();
    for entry in fs::read_dir(&translations)
        .with_context(|| format!("reading {}", translations.display()))?
    {
        let path = entry?.path();
        if let Some(language) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".json"))
        {
            existing.insert(language.to_owned(), json(&path)?);
        }
    }

    let output = generate(Input {
        catalog,
        registry,
        strings,
        existing,
    })?;
    let mut files = vec![(registry_path, output.registry.to_json())];
    for (language, content) in output.files {
        files.push((translations.join(format!("{language}.json")), content));
    }

    let mut stale = 0;
    for (path, content) in files {
        if fs::read_to_string(&path).ok().as_deref() == Some(content.as_str()) {
            continue;
        }
        if args.check {
            eprintln!("not up to date: {}", path.display());
            stale += 1;
        } else {
            fs::write(&path, content).with_context(|| format!("writing {}", path.display()))?;
            println!("wrote {}", path.display());
        }
    }
    if stale > 0 {
        eprintln!("run `cargo run -p wism-translations` and commit the result");
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

fn json(path: &Path) -> Result<Value> {
    serde_json::from_str(&read(path)?).with_context(|| format!("parsing {}", path.display()))
}
