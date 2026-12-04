//! Sampling intervals and per-value overrides of `run`: flags, environment and an optional
//! TOML file. A flag wins over its environment variable, which wins over the file, which wins
//! over the default.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use clap::Args;
use serde::Deserialize;
use wism_bridge::sampling::{MIN_SECS, Overrides, Sampling};

fn secs() -> clap::builder::RangedI64ValueParser<u16> {
    clap::value_parser!(u16).range(i64::from(MIN_SECS)..)
}

#[derive(Args, Clone, Debug, Default)]
pub(crate) struct SamplingArgs {
    /// TOML file with the sampling intervals and overrides (`[sampling]`).
    #[arg(long, env = "WISM_CONFIG")]
    config: Option<PathBuf>,
    /// How often the gateway samples the important live values, in seconds (at least 10)
    /// [default: 60].
    #[arg(long, env = "WISM_SAMPLING_FAST_SECS", value_parser = secs())]
    sampling_fast_secs: Option<u16>,
    /// How often it samples the other live values, in seconds (at least 10) [default: 60].
    #[arg(long, env = "WISM_SAMPLING_MEASURED_SECS", value_parser = secs())]
    sampling_measured_secs: Option<u16>,
    /// How often it samples settings, counters and static values, in seconds (at least 10)
    /// [default: 300].
    #[arg(long, env = "WISM_SAMPLING_SLOW_SECS", value_parser = secs())]
    sampling_slow_secs: Option<u16>,
    /// Classes of single values, `device/key=class` separated by commas, e.g.
    /// `cgb_2_1/180005=fast,mm_1/40027=slow`; added to those of the file.
    #[arg(long, env = "WISM_SAMPLING_OVERRIDES")]
    sampling_overrides: Option<Overrides>,
}

/// The config file.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    sampling: FileSampling,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileSampling {
    fast: Option<u16>,
    measured: Option<u16>,
    slow: Option<u16>,
    /// `"device/key" = "class"`.
    #[serde(default)]
    overrides: BTreeMap<String, String>,
}

impl SamplingArgs {
    pub(crate) fn sampling(&self) -> anyhow::Result<Sampling> {
        let file = match &self.config {
            Some(path) => read(path)?,
            None => File::default(),
        };
        let default = Sampling::default();
        let mut overrides = Overrides::default();
        for (value, class) in &file.sampling.overrides {
            overrides
                .insert(value, class)
                .context("[sampling.overrides] in the config file")?;
        }
        if let Some(more) = &self.sampling_overrides {
            overrides.0.extend(more.0.clone());
        }
        let sampling = Sampling {
            fast_secs: self
                .sampling_fast_secs
                .or(file.sampling.fast)
                .unwrap_or(default.fast_secs),
            measured_secs: self
                .sampling_measured_secs
                .or(file.sampling.measured)
                .unwrap_or(default.measured_secs),
            slow_secs: self
                .sampling_slow_secs
                .or(file.sampling.slow)
                .unwrap_or(default.slow_secs),
            overrides,
        };
        sampling.validate()?;
        Ok(sampling)
    }
}

fn read(path: &Path) -> anyhow::Result<File> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading the config file {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("in the config file {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use wism_bridge::sampling::SamplingClass;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        sampling: SamplingArgs,
    }

    fn parse(args: &[&str]) -> Result<SamplingArgs, clap::Error> {
        Cli::try_parse_from(["wism"].iter().chain(args)).map(|cli| cli.sampling)
    }

    fn file(name: &str, content: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("wism-{}-{name}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn defaults_to_a_minute_for_live_values_and_five_for_the_rest() {
        let sampling = parse(&[]).unwrap().sampling().unwrap();
        assert_eq!(sampling, Sampling::default());
    }

    #[test]
    fn intervals_are_at_least_ten_seconds() {
        let args = parse(&[
            "--sampling-fast-secs",
            "10",
            "--sampling-measured-secs",
            "30",
            "--sampling-slow-secs",
            "900",
        ])
        .unwrap();
        let s = args.sampling().unwrap();
        assert_eq!((s.fast_secs, s.measured_secs, s.slow_secs), (10, 30, 900));
        for flag in [
            "--sampling-fast-secs",
            "--sampling-measured-secs",
            "--sampling-slow-secs",
        ] {
            assert!(parse(&[flag, "9"]).is_err(), "{flag}");
            assert!(parse(&[flag, "65536"]).is_err(), "{flag}");
        }
    }

    #[test]
    fn overrides_name_device_key_and_class() {
        let args = parse(&[
            "--sampling-overrides",
            "cgb_2_1/180005=fast,mm_1/40027=slow",
        ])
        .unwrap();
        let o = args.sampling().unwrap().overrides;
        assert_eq!(
            o.0.get(&("mm_1".into(), "40027".into())),
            Some(&SamplingClass::Slow)
        );
        assert!(parse(&["--sampling-overrides", "cgb_2_1/180005=quick"]).is_err());
    }

    /// A flag (or its environment variable) wins over the file, the file over the default.
    #[test]
    fn the_config_file_comes_between_flags_and_defaults() {
        let path = file(
            "sampling.toml",
            r#"
[sampling]
fast = 10
measured = 30

[sampling.overrides]
"cgb_2_1/180005" = "fast"
"mm_1/40027" = "slow"
"#,
        );
        let config = path.to_str().unwrap();
        let args = parse(&[
            "--config",
            config,
            "--sampling-measured-secs",
            "45",
            "--sampling-overrides",
            "mm_1/40027=measured",
        ])
        .unwrap();
        let s = args.sampling().unwrap();
        assert_eq!((s.fast_secs, s.measured_secs, s.slow_secs), (10, 45, 300));
        let overrides: Vec<_> = s.overrides.0.into_iter().collect();
        assert_eq!(
            overrides,
            [
                (("cgb_2_1".into(), "180005".into()), SamplingClass::Fast),
                (("mm_1".into(), "40027".into()), SamplingClass::Measured),
            ]
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_wrong_config_file_fails_at_start() {
        for (name, content) in [
            ("short.toml", "[sampling]\nfast = 5\n"),
            ("class.toml", "[sampling.overrides]\n\"a/1\" = \"quick\"\n"),
            ("typo.toml", "[sampling]\nfsat = 10\n"),
            ("syntax.toml", "[sampling\n"),
        ] {
            let path = file(name, content);
            let args = parse(&["--config", path.to_str().unwrap()]).unwrap();
            assert!(args.sampling().is_err(), "{name}");
            std::fs::remove_file(path).unwrap();
        }
        let missing = parse(&["--config", "/nonexistent/wism.toml"]).unwrap();
        assert!(missing.sampling().is_err());
    }
}
