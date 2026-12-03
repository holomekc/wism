//! The heating check of one device: which rule groups run, with the user's configuration
//! applied. See docs/heating-check.md, "Configuration".

use std::collections::{BTreeSet, HashMap};

use crate::kpi::Window;
use crate::roles::{Roles, Unsupported, boiler_inputs, hygiene_inputs};
use crate::rules::{
    Finding, RULES, Rule, RuleGroup, Severity, check_boiler, check_hygiene, rule_by_id,
};
use crate::series::Series;

/// What the user switched on. The default runs every rule from severity info on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The heating check as a whole; off gives no findings at all.
    pub enabled: bool,
    /// Ids of the rules that are off ([`crate::rules::RULES`]). Unknown ids are kept, so a
    /// configuration survives a rule that is renamed or removed; see [`Config::unknown_rules`].
    pub disabled_rules: BTreeSet<String>,
    /// Findings below this severity are left out.
    pub min_severity: Severity,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            disabled_rules: BTreeSet::new(),
            min_severity: Severity::Info,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{0:?} is not on or off")]
    Switch(String),
    #[error("{0:?} is not a severity (info, warning)")]
    Severity(String),
}

impl Config {
    /// Parses the text form of the bridge settings (`WISM_HEATING_CHECK`,
    /// `WISM_HEATING_CHECK_DISABLED_RULES`, `WISM_HEATING_CHECK_MIN_SEVERITY`); `None` or
    /// blank keeps the default. `enabled`: `on`/`off`, `true`/`false`, `yes`/`no`, `1`/`0`;
    /// `disabled_rules`: rule ids separated by commas; `min_severity`: `info` or `warning`.
    /// Case and surrounding spaces do not matter.
    pub fn parse(
        enabled: Option<&str>,
        disabled_rules: Option<&str>,
        min_severity: Option<&str>,
    ) -> Result<Self, ConfigError> {
        let mut config = Self::default();
        if let Some(v) = given(enabled) {
            config.enabled = match v.as_str() {
                "on" | "true" | "yes" | "1" => true,
                "off" | "false" | "no" | "0" => false,
                _ => return Err(ConfigError::Switch(v)),
            };
        }
        if let Some(v) = given(disabled_rules) {
            config.disabled_rules = v
                .split(',')
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .collect();
        }
        if let Some(v) = given(min_severity) {
            config.min_severity = match v.as_str() {
                "info" => Severity::Info,
                "warning" => Severity::Warning,
                _ => return Err(ConfigError::Severity(v)),
            };
        }
        Ok(config)
    }

    /// The rules that can give findings: none with the check off, otherwise every rule that
    /// is not switched off and not below the minimum severity. One entity per active rule.
    pub fn active_rules(&self) -> impl Iterator<Item = &'static Rule> + '_ {
        RULES.iter().filter(|r| self.is_active(r))
    }

    /// Whether the finding passes the configuration.
    pub fn allows(&self, finding: &Finding) -> bool {
        rule_by_id(finding.id).is_some_and(|r| self.is_active(r))
    }

    /// Switched-off ids that name no rule (a typo, or a rule that no longer exists): for a
    /// warning in the log.
    pub fn unknown_rules(&self) -> impl Iterator<Item = &str> {
        self.disabled_rules
            .iter()
            .map(String::as_str)
            .filter(|id| rule_by_id(id).is_none())
    }

    fn is_active(&self, rule: &Rule) -> bool {
        self.enabled && rule.severity >= self.min_severity && !self.disabled_rules.contains(rule.id)
    }
}

/// A trimmed, lower-case value; `None` when missing or blank.
fn given(v: Option<&str>) -> Option<String> {
    v.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty())
}

/// The result of the heating check for one device.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    /// The findings the configuration lets through.
    pub findings: Vec<Finding>,
    /// Rule groups with an active rule that could not run on this device, and why.
    pub skipped: Vec<(RuleGroup, Unsupported)>,
}

/// Runs every rule group that has an active rule on the device's samples (see
/// [`boiler_inputs`] for the samples). Groups without an active rule are not computed.
pub fn run(
    config: &Config,
    roles: &Roles,
    window: Window,
    samples: &HashMap<u32, Series<f64>>,
) -> Report {
    let mut report = Report::default();
    for group in [RuleGroup::Boiler, RuleGroup::DhwHygiene] {
        if !config.active_rules().any(|r| r.group == group) {
            continue;
        }
        let findings = match group {
            RuleGroup::Boiler => boiler_inputs(roles, window, samples).map(|i| check_boiler(&i)),
            RuleGroup::DhwHygiene => {
                hygiene_inputs(roles, window, samples).map(|i| check_hygiene(&i))
            }
        };
        match findings {
            Ok(f) => report
                .findings
                .extend(f.into_iter().filter(|f| config.allows(f))),
            Err(reason) => report.skipped.push((group, reason)),
        }
    }
    report
}
