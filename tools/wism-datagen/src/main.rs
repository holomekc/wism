//! `wism-datagen --xml <dir> --conditions <dir> --source "WOLF Smartset 4.0.7" --out catalog.json`

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::Parser;
use wism_model::catalog::{Catalog, CatalogData, FORMAT};

#[derive(Parser)]
#[command(about = "Generates the wism catalog from the data files of the official WOLF client")]
struct Args {
    /// Directory with the decrypted XML files (device.xml, parameter.xml, ...).
    #[arg(long)]
    xml: PathBuf,
    /// Directory with the decompiled condition classes (C_*.cs).
    #[arg(long)]
    conditions: PathBuf,
    /// Description of the data source, stored in the catalog.
    #[arg(long)]
    source: String,
    #[arg(long)]
    out: PathBuf,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let read = |name: &str| -> Result<String> {
        let path = args.xml.join(name);
        fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))
    };

    let mut devices = wism_datagen::devices(&read("device.xml")?).context("device.xml")?;
    let schematics =
        wism_datagen::schematics(&read("schema_view.xml")?).context("schema_view.xml")?;
    wism_datagen::mark_schematic(&mut devices, &schematics);
    let parameters =
        wism_datagen::parameters(&read("parameter.xml")?, &read("parameter_order.xml")?)
            .context("parameter.xml")?;
    let converters = wism_datagen::converters(&read("converter.xml")?).context("converter.xml")?;
    let views = wism_datagen::views(&read("gui.xml")?).context("gui.xml")?;
    let faults =
        wism_datagen::faults(&read("fault_messages.xml")?).context("fault_messages.xml")?;
    let conditions = conditions(&args.conditions)?;

    let mut wanted = BTreeSet::new();
    for p in &parameters {
        wanted.insert(p.name.clone());
        wanted.extend(p.options.iter().map(|o| o.text.clone()));
        wanted.extend(p.unit.clone());
    }
    for v in &views {
        wanted.extend([v.tab.clone(), v.group.clone(), v.menu.clone()]);
        wanted.extend(
            v.sub_menu
                .iter()
                .flat_map(|s| s.split('/').map(str::to_owned)),
        );
    }
    wanted.extend(faults.iter().map(|f| f.text.clone()));
    let texts = wism_datagen::texts(&read("dictionary.xml")?, &wanted).context("dictionary.xml")?;

    let data = CatalogData {
        format: FORMAT,
        source: args.source,
        devices,
        parameters,
        converters,
        views,
        conditions,
        faults,
        texts,
    };
    let json = serde_json::to_string(&data)?;
    // Refuse to write a catalog wism could not load.
    let catalog = Catalog::from_json(&json).context("generated catalog does not load")?;
    fs::write(&args.out, json).with_context(|| format!("writing {}", args.out.display()))?;

    let unsupported = data
        .converters
        .iter()
        .filter(|c| {
            matches!(
                c.spec,
                wism_model::catalog::ConverterSpec::Unsupported { .. }
            )
        })
        .count();
    println!(
        "{} devices, {} parameters, {} converters ({unsupported} unsupported), {} views, {} conditions, {} faults, {} texts in {} languages",
        catalog.devices().len(),
        data.parameters.len(),
        data.converters.len(),
        data.views.len(),
        data.conditions.len(),
        data.faults.len(),
        data.texts.len(),
        catalog.languages().len(),
    );
    Ok(())
}

fn conditions(dir: &Path) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !(id.starts_with("C_") && path.extension().is_some_and(|e| e == "cs")) {
            continue;
        }
        let source = fs::read_to_string(&path)?;
        let expr =
            wism_datagen::condition_source(&source).with_context(|| path.display().to_string())?;
        out.insert(id.to_owned(), expr);
    }
    Ok(out)
}
