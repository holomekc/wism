//! Converts the data files of the official WOLF client (decrypted XML) and its compiled
//! visibility conditions (decompiled C#) into a wism catalog.
//!
//! Each function handles one source file and is tested on excerpts; `main` wires them up.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Context, Result, anyhow, bail};
use roxmltree::{Document, Node};
use wism_model::catalog::{
    ConverterSpec, ConverterTemplate, DescriptorKind, DeviceTemplate, FaultMessage, ListOption,
    ParameterDescriptor, ParameterRef, ViewRef, ViewTemplate,
};

/// Language codes of the official client → ISO 639-1.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("BUL", "bg"),
    ("CHN", "zh"),
    ("CZE", "cs"),
    ("DNK", "da"),
    ("ESP", "es"),
    ("EST", "et"),
    ("FRA", "fr"),
    ("GBR", "en"),
    ("GRC", "el"),
    ("HRV", "hr"),
    ("HUN", "hu"),
    ("ITA", "it"),
    ("LTU", "lt"),
    ("LVA", "lv"),
    ("NLD", "nl"),
    ("POL", "pl"),
    ("POR", "pt"),
    ("ROU", "ro"),
    ("RUS", "ru"),
    ("SVK", "sk"),
    ("TUR", "tr"),
];

pub fn devices(xml: &str) -> Result<Vec<DeviceTemplate>> {
    let doc = parse(xml)?;
    elements(doc.root_element(), "DeviceTemplates")
        .flat_map(|list| elements(list, "DeviceTemplate"))
        .map(|d| {
            let parameters = elements(d, "ParameterReferenceList")
                .flat_map(|l| elements(l, "ParameterReference"))
                .map(|r| {
                    Ok(ParameterRef {
                        ptid: attr_num(r, "PTID")?,
                        expert_only: attr_bool(r, "ExpertOnly").unwrap_or(true),
                        preload: attr_bool(r, "Preload").unwrap_or(false),
                        dependent: attr_bool(r, "IsDependent").unwrap_or(false),
                        schematic: false,
                    })
                })
                .collect::<Result<_>>()?;
            Ok(DeviceTemplate {
                dtid: attr_num(d, "DTID")?,
                name: attr(d, "Name")?.to_owned(),
                five_infonumbers: child_bool(d, "EnableEBus5InfoNumberTelegram"),
                own_fault_history: child_bool(d, "HasOwnFaultMessageHistory"),
                parameters,
            })
        })
        .collect()
}

pub fn parameters(xml: &str, order_xml: &str) -> Result<Vec<ParameterDescriptor>> {
    let order_doc = parse(order_xml)?;
    let order: HashMap<u32, u32> = order_doc
        .descendants()
        .filter(|n| n.has_tag_name("ParameterOrder"))
        .map(|n| Ok((attr_num(n, "PTID")?, attr_num(n, "SortId")?)))
        .collect::<Result<_>>()?;

    let doc = parse(xml)?;
    elements(doc.root_element(), "ParameterList")
        .flat_map(|l| l.children().filter(Node::is_element))
        .map(|p| {
            let ptid = attr_num(p, "PTID")?;
            descriptor(p, ptid, order.get(&ptid).copied())
                .with_context(|| format!("parameter {ptid}"))
        })
        .collect()
}

fn descriptor(p: Node, ptid: u32, sort: Option<u32>) -> Result<ParameterDescriptor> {
    let kind = match p.tag_name().name() {
        "NumericParameterDescriptor" => DescriptorKind::Numeric,
        "ListParameterDescriptor" => DescriptorKind::List,
        "TextParameterDescriptor" => DescriptorKind::Text,
        "OtherParameterDescriptor" => DescriptorKind::Other,
        other => bail!("unknown descriptor {other}"),
    };
    let text = |name| child_text(p, name).map(str::to_owned);
    Ok(ParameterDescriptor {
        ptid,
        kind,
        name: child_text(p, "Name").context("no Name")?.to_owned(),
        service_code: text("Comment"),
        unit: text("UnitName"),
        internal_unit: text("InternalUnitName"),
        control: child_text(p, "ControlType")
            .context("no ControlType")?
            .to_owned(),
        app: child_bool(p, "App"),
        remove_condition: condition_id(p, "RemoveConditionId"),
        read_only_condition: condition_id(p, "ReadOnlyConditionId"),
        inactive_condition: condition_id(p, "InactiveConditionId"),
        client_choose_condition: text("ClientChooseCondition"),
        min: text("MinValueCondition").or_else(|| text("MinValue")),
        max: text("MaxValueCondition").or_else(|| text("MaxValue")),
        step: child_text(p, "StepWidth")
            .map(|s| s.parse().with_context(|| format!("StepWidth {s:?}")))
            .transpose()?,
        decimals: child_num(p, "Decimals")?,
        options: child_text(p, "KeyValueList")
            .map(options)
            .transpose()?
            .unwrap_or_default(),
        no_data_point: child_bool(p, "NoDataPoint"),
        protocol: child_bool(p, "Protocol"),
        depends_on: ints(p, "IDependOnPTIDs")?,
        dependent_definition: text("DependentDefinitionId"),
        sort,
    })
}

/// `value;text;value;text...`
fn options(list: &str) -> Result<Vec<ListOption>> {
    let parts: Vec<&str> = list.split(';').collect();
    if !parts.len().is_multiple_of(2) {
        bail!("odd number of fields in KeyValueList {list:?}");
    }
    parts
        .chunks(2)
        .map(|kv| {
            Ok(ListOption {
                value: kv[0]
                    .trim()
                    .parse()
                    .with_context(|| format!("option value {:?}", kv[0]))?,
                text: kv[1].to_owned(),
            })
        })
        .collect()
}

/// The ids default to `False` when absent.
fn condition_id(p: Node, name: &str) -> String {
    child_text(p, name).unwrap_or("False").to_owned()
}

pub fn converters(xml: &str) -> Result<Vec<ConverterTemplate>> {
    let doc = parse(xml)?;
    elements(doc.root_element(), "ConverterTemplates")
        .flat_map(|l| l.children().filter(Node::is_element))
        .map(|c| {
            let ctid = attr_num(c, "CTID")?;
            let template = || -> Result<ConverterTemplate> {
                Ok(ConverterTemplate {
                    ctid,
                    spec: converter(c)?,
                    processing: child_text(c, "BusconfigProcessingType").map(str::to_owned),
                    service_read: child_num(c, "ServiceReadNumber")?,
                    service_write: child_num(c, "ServiceWriteNumber")?,
                })
            };
            template().with_context(|| format!("converter {ctid}"))
        })
        .collect()
}

fn converter(c: Node) -> Result<ConverterSpec> {
    let tag = c.tag_name().name();
    let num = |name| child_num::<u16>(c, name)?.with_context(|| format!("no {name}"));
    let format = || child_text(c, "Type").unwrap_or_default().to_owned();
    // The official client sorts telegram lists ascending when it loads them.
    let telegrams = || -> Result<Vec<u16>> {
        let mut t = ints::<u16>(c, "TelegramNumbers")?;
        t.sort_unstable();
        Ok(t)
    };
    let gateway = |c: Node| {
        child_text(c, "XMLName").map(|field| ConverterSpec::Gateway {
            field: field.to_owned(),
            format: format(),
        })
    };
    let spec = match tag {
        "NumericConverter16Template"
        | "READONLY_Bit0to3ConverterTemplate"
        | "READONLY_Bit4to7ConverterTemplate" => match gateway(c) {
            Some(g) => g,
            None => ConverterSpec::Numeric16 {
                telegram: num("TelegramNr")?,
                format: format(),
            },
        },
        "NullConverterTemplate" => gateway(c).unwrap_or(ConverterSpec::Unsupported {
            template: tag.to_owned(),
        }),
        "NumericConverter32Template" => ConverterSpec::Numeric32 {
            low: num("TelegramNrLow")?,
            high: num("TelegramNrHigh")?,
        },
        "BinaryReadOnlyConverterTemplate" => ConverterSpec::Bit {
            telegram: num("TelegramNr")?,
            bit: child_num(c, "Bitnumber")?,
            on_value: child_num(c, "OnValue")?.unwrap_or(1),
            format: format(),
        },
        "MixerStateConverterTemplate" => ConverterSpec::Mixer {
            open: num("TelegramNrOpen")?,
            close: num("TelegramNrClose")?,
        },
        "DateTimeConverterTemplate" => match format().as_str() {
            "Date_DD_MM_YY" => ConverterSpec::Date {
                telegrams: telegrams()?,
            },
            "TIME_hh_mm_ss" => ConverterSpec::Time {
                telegrams: telegrams()?,
            },
            other => bail!("unknown date/time type {other}"),
        },
        "BM2DateConverterTemplate" => ConverterSpec::Bm2Date {
            telegram: num("TelegramNr")?,
        },
        "BM2TimeConverterTemplate" => ConverterSpec::Bm2Time {
            telegram: num("TelegramNr")?,
        },
        "SolarStatisticConverterTemplate" => ConverterSpec::SolarStatistic {
            telegrams: telegrams()?,
        },
        "TimespanConverterTemplate" => ConverterSpec::Timespan {
            telegrams: telegrams()?,
        },
        "TimeprogConverterTemplate" => ConverterSpec::Timeprog {
            telegrams: telegrams()?,
        },
        "UnicodeTextConverter" => ConverterSpec::UnicodeText {
            telegrams: telegrams()?,
        },
        _ => ConverterSpec::Unsupported {
            template: tag.to_owned(),
        },
    };
    Ok(spec)
}

pub fn views(xml: &str) -> Result<Vec<ViewTemplate>> {
    let doc = parse(xml)?;
    elements(doc.root_element(), "ViewTemplates")
        .flat_map(|l| elements(l, "ViewTemplate"))
        .map(|v| {
            let menu = elements(v, "MenuEntry").next().context("no MenuEntry")?;
            let mut sub_menu = Vec::new();
            let mut node = elements(menu, "SubMenuEntry").next();
            while let Some(n) = node {
                sub_menu.push(attr(n, "Name")?);
                node = elements(n, "SubMenuEntry").next();
            }
            let refs = elements(v, "ParameterReference")
                .map(|r| {
                    Ok(ViewRef {
                        ptid: attr_num(r, "ParameterDescriptorId")?,
                        dtid: attr_num(r, "DTID")?,
                        choose: attr(r, "ChooseConditionId").unwrap_or("True").to_owned(),
                        read_only: attr(r, "ReadOnlyConditionId").unwrap_or("False").to_owned(),
                    })
                })
                .collect::<Result<_>>()?;
            Ok(ViewTemplate {
                id: attr(v, "Id")?.to_owned(),
                tab: child_text(v, "TabName").unwrap_or_default().to_owned(),
                group: child_text(v, "GroupName").unwrap_or_default().to_owned(),
                menu: attr(menu, "Name")?.to_owned(),
                sub_menu: (!sub_menu.is_empty()).then(|| sub_menu.join("/")),
                sort: child_num(v, "SortId")?.unwrap_or(0),
                expert: child_bool(v, "IsExpertView"),
                group_editable: child_text(v, "GroupNameEditableType").map(str::to_owned),
                refs,
            })
        })
        .collect()
}

/// The plant schematics (`schema_view.xml`): per device template (DTID), the parameters shown
/// at the ports of any configuration. Ports without a parameter and those never shown are
/// left out.
pub fn schematics(xml: &str) -> Result<BTreeMap<u32, BTreeSet<u32>>> {
    let doc = parse(xml)?;
    let mut out: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for view in doc
        .descendants()
        .filter(|n| n.has_tag_name("SchemaViewTemplate"))
    {
        let dtid = attr_num(view, "DTID")?;
        for port in view.descendants().filter(|n| n.has_tag_name("PDescDTO")) {
            if attr(port, "ChooseCondition").unwrap_or("True") == "False" {
                continue;
            }
            let ptid: i64 = child_num(port, "PTID")?.context("PDescDTO without PTID")?;
            if let Ok(ptid) = u32::try_from(ptid) {
                out.entry(dtid).or_default().insert(ptid);
            }
        }
    }
    Ok(out)
}

/// Marks the template's own parameters (not the dependent ones) that its plant schematic shows.
pub fn mark_schematic(devices: &mut [DeviceTemplate], schematics: &BTreeMap<u32, BTreeSet<u32>>) {
    for device in devices {
        let Some(shown) = schematics.get(&device.dtid) else {
            continue;
        };
        for r in &mut device.parameters {
            r.schematic = !r.dependent && shown.contains(&r.ptid);
        }
    }
}

pub fn faults(xml: &str) -> Result<Vec<FaultMessage>> {
    let doc = parse(xml)?;
    doc.descendants()
        .filter(|n| n.has_tag_name("FaultMessage"))
        .map(|f| {
            Ok(FaultMessage {
                id: attr_num(f, "faultMessageTemplateId")?,
                code: attr_num(f, "code")?,
                dtids: attr(f, "dtids")?
                    .split_whitespace()
                    .map(|d| d.parse().with_context(|| format!("dtid {d:?}")))
                    .collect::<Result<_>>()?,
                text: attr(f, "text")?.to_owned(),
            })
        })
        .collect()
}

/// Translations of the wanted German texts, keyed by ISO language code. Empty translations are
/// left out; `$…$` markers of the official client are removed.
pub fn texts(
    xml: &str,
    wanted: &BTreeSet<String>,
) -> Result<BTreeMap<String, BTreeMap<String, String>>> {
    let doc = parse(xml)?;
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for entry in doc
        .descendants()
        .filter(|n| n.has_tag_name("TextTableEntry"))
    {
        let Some(german) = child_text(entry, "DEU").map(unmark) else {
            continue;
        };
        if !wanted.contains(german) {
            continue;
        }
        let translations = out.entry(german.to_owned()).or_default();
        for (code, iso) in LANGUAGES {
            if let Some(t) = child_text(entry, code)
                .map(unmark)
                .filter(|t| !t.is_empty())
            {
                translations
                    .entry((*iso).to_owned())
                    .or_insert_with(|| t.to_owned());
            }
        }
    }
    out.retain(|_, t| !t.is_empty());
    Ok(out)
}

fn unmark(s: &str) -> &str {
    s.strip_prefix('$')
        .and_then(|s| s.strip_suffix('$'))
        .unwrap_or(s)
}

/// The boolean expression of a decompiled condition class (`if (<expr>) { return true; }`).
pub fn condition_source(cs: &str) -> Result<String> {
    let (_, after) = cs.split_once("public bool Met(").context("no Met method")?;
    // Skip the rest of the signature, then expect exactly
    // `{ if (<expr>) { return true; } return false; }`.
    let lines: Vec<&str> = after
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(7)
        .collect();
    let [
        open,
        condition,
        "{",
        "return true;",
        "}",
        "return false;",
        close,
    ] = lines[..]
    else {
        bail!("unexpected Met body {lines:?}");
    };
    if open != "{" || close != "}" {
        bail!("unexpected Met body {lines:?}");
    }
    let expr = condition
        .strip_prefix("if (")
        .and_then(|l| l.strip_suffix(')'))
        .ok_or_else(|| anyhow!("unexpected if statement {condition:?}"))?;
    Ok(expr.to_owned())
}

// ---------------------------------------------------------------------------------------
// XML helpers

fn parse(xml: &str) -> Result<Document<'_>> {
    // The files start with a byte order mark.
    Document::parse(xml.trim_start_matches('\u{feff}')).context("invalid XML")
}

fn elements<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |n| n.has_tag_name(name))
}

fn attr<'a>(node: Node<'a, '_>, name: &str) -> Result<&'a str> {
    node.attribute(name)
        .with_context(|| format!("{} without {name}", node.tag_name().name()))
}

fn attr_num<T: std::str::FromStr>(node: Node, name: &str) -> Result<T> {
    let s = attr(node, name)?;
    s.trim()
        .parse()
        .map_err(|_| anyhow!("{name}={s:?} is not a number"))
}

fn attr_bool(node: Node, name: &str) -> Option<bool> {
    node.attribute(name).map(|v| v.eq_ignore_ascii_case("true"))
}

fn child_text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.children()
        .find(|n| n.has_tag_name(name))
        .and_then(|n| n.text())
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

fn child_num<T: std::str::FromStr>(node: Node, name: &str) -> Result<Option<T>> {
    child_text(node, name)
        .map(|s| {
            s.parse()
                .map_err(|_| anyhow!("{name}={s:?} is not a number"))
        })
        .transpose()
}

fn child_bool(node: Node, name: &str) -> bool {
    child_text(node, name).is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

/// Numbers in `<name><int>1</int>…</name>` or `<name><unsignedShort>1</unsignedShort>…</name>`.
fn ints<T: std::str::FromStr>(node: Node, name: &str) -> Result<Vec<T>> {
    node.children()
        .filter(|n| n.has_tag_name(name))
        .flat_map(|n| n.children().filter(Node::is_element))
        .map(|n| {
            let s = n.text().unwrap_or_default().trim();
            s.parse()
                .map_err(|_| anyhow!("{name}: {s:?} is not a number"))
        })
        .collect()
}
