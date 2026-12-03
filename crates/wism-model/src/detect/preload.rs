//! Step 2: build the topology (phase C) and list the preload parameters (start of phase D).
//!
//! The official client stores busconfig values as parameters: the converter of an info number
//! is the first converter of the device template that reads it
//! (`GetConverterTemplateByTelegrNumber`), and the value becomes parameter
//! `ctid * 100000 + index`. Preload parameters are added afterwards with `TryAdd`, so a
//! preload parameter that is also a busconfig value is not read again.

use std::collections::HashSet;

use super::identify::{Identification, PreflightRead};
use super::template::{DeviceType, dtid};
use super::values::PreflightValues;
use super::{Detection, DeviceKey, Issue, ParameterValues, PreloadRead, topology};
use crate::catalog::{Catalog, ConverterSpec, ConverterTemplate};
use crate::convert::ConvertError;
use crate::value::Value;

/// Why raw bytes could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("no converter of template {template} reads info number {infonumber}")]
    NoConverter { template: u32, infonumber: u16 },
    #[error("parameter {0} has no converter")]
    MissingConverter(u32),
    #[error(transparent)]
    Convert(#[from] ConvertError),
}

/// The single info number of a converter (`TelegramNr`); `None` for converters that read
/// several or none.
pub(crate) fn telegram_nr(spec: &ConverterSpec) -> Option<u16> {
    match spec {
        ConverterSpec::Numeric16 { telegram, .. }
        | ConverterSpec::Bit { telegram, .. }
        | ConverterSpec::Bm2Date { telegram }
        | ConverterSpec::Bm2Time { telegram } => Some(*telegram),
        _ => None,
    }
}

/// `GetConverterTemplateByTelegrNumber`: the first converter of the template, in data order,
/// that reads exactly this info number.
pub(crate) fn converter_by_telegram(
    catalog: &Catalog,
    template: u32,
    infonumber: u16,
) -> Option<&ConverterTemplate> {
    catalog
        .converters()
        .iter()
        .find(|c| dtid::of_ptid(c.ctid) == template && telegram_nr(&c.spec) == Some(infonumber))
}

/// Decodes the answer to a preflight read. `Ok(None)` means the device reported the value as
/// not available.
pub fn decode_preflight(
    catalog: &Catalog,
    read: &PreflightRead,
    raw: &[u8],
) -> Result<Option<Value>, DecodeError> {
    let converter = converter_by_telegram(catalog, read.template, read.infonumber).ok_or(
        DecodeError::NoConverter {
            template: read.template,
            infonumber: read.infonumber,
        },
    )?;
    decode(converter, raw)
}

/// Decodes the answer to a preload read. `Ok(None)` also covers values that do not come from
/// the bus (gateway values) and converters wism does not support.
pub fn decode_preload(
    catalog: &Catalog,
    read: &PreloadRead,
    raw: &[u8],
) -> Result<Option<Value>, DecodeError> {
    let converter = catalog
        .converter(read.ptid)
        .ok_or(DecodeError::MissingConverter(read.ptid))?;
    decode(converter, raw)
}

fn decode(converter: &ConverterTemplate, raw: &[u8]) -> Result<Option<Value>, DecodeError> {
    match converter.spec.converter() {
        Some(c) => Ok(c.decode(raw)?),
        None => Ok(None),
    }
}

/// Step 2: phase C, then the preload reads.
pub fn build_topology(
    identification: &Identification,
    preflight: &PreflightValues,
    catalog: &Catalog,
) -> Detection {
    let topology = topology::build(identification, preflight);
    let mut issues = Vec::new();

    // Busconfig values become parameters of their device (`AddParameterByInfonumber`). A
    // parameter is registered even when the device did not answer.
    let mut registered = HashSet::new();
    let mut values = ParameterValues::new();
    for read in &identification.preflight {
        let Some(converter) = converter_by_telegram(catalog, read.template, read.infonumber) else {
            // The official client throws here and the gateway never comes online.
            let issue = Issue::NoConverter {
                template: read.template,
                infonumber: read.infonumber,
            };
            if !issues.contains(&issue) {
                issues.push(issue);
            }
            continue;
        };
        let key = (converter.ctid, read.index);
        if registered.insert(key)
            && let Some(value) = preflight.get(&(read.read_bus_address, read.infonumber))
        {
            values.insert(key, value.clone());
        }
    }

    // Preload parameters of the visible devices, Modbus block devices excluded.
    let mut preload: Vec<PreloadRead> = Vec::new();
    for device in topology
        .visible()
        .filter(|d| d.device_type != DeviceType::ModbusBloc)
    {
        let key = DeviceKey::of(device);
        let Some(template) = catalog.device(device.dtid) else {
            // `GetDeviceTemplateById` throws in the official client.
            let issue = Issue::NoTemplate(key);
            if !issues.contains(&issue) {
                issues.push(issue);
            }
            continue;
        };
        for p in template.parameters.iter().filter(|p| p.preload) {
            // `TryAdd`: busconfig values and parameters of an earlier device with the same
            // template and index keep their registration.
            if !registered.insert((p.ptid, device.index)) {
                continue;
            }
            let converter = catalog.converter(p.ptid);
            preload.push(PreloadRead {
                device: key,
                ptid: p.ptid,
                read_bus_address: device.read_bus_address,
                telegrams: converter.map(|c| c.spec.telegrams()).unwrap_or_default(),
                gateway_field: converter.and_then(|c| match &c.spec {
                    ConverterSpec::Gateway { field, .. } => Some(field.clone()),
                    _ => None,
                }),
            });
        }
    }

    Detection {
        topology,
        values,
        preload,
        skipped: identification.skipped.clone(),
        issues,
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::*;
    use crate::detect::testing::{catalog, reference_identification, reference_preflight};

    fn num(v: i64) -> Value {
        Value::Number(Decimal::from(v))
    }

    #[test]
    fn converters_are_found_by_info_number_within_the_template() {
        let c = catalog();
        // 170001 reads 10033 too, but belongs to another template; 180003 reads two numbers.
        assert_eq!(
            converter_by_telegram(&c, dtid::CGB_2, 10033).map(|c| c.ctid),
            Some(180001)
        );
        // Two converters read 10075: the first one in data order wins.
        assert_eq!(
            converter_by_telegram(&c, dtid::CGB_2, 10075).map(|c| c.ctid),
            Some(180002)
        );
        assert_eq!(converter_by_telegram(&c, dtid::CGB_2, 2751), None);
    }

    #[test]
    fn preflight_values_are_decoded_with_the_template_converter() {
        let c = catalog();
        let read = PreflightRead {
            read_bus_address: 0x51,
            infonumber: 2593,
            template: dtid::MM,
            index: 1,
        };
        assert_eq!(decode_preflight(&c, &read, &[0, 8]), Ok(Some(num(8))));
        assert_eq!(decode_preflight(&c, &read, &[0x80, 0]), Ok(None));
        assert!(matches!(
            decode_preflight(&c, &read, &[8]),
            Err(DecodeError::Convert(ConvertError::Length { .. }))
        ));
        let unknown = PreflightRead {
            infonumber: 2751,
            template: dtid::CGB_2,
            ..read
        };
        assert_eq!(
            decode_preflight(&c, &unknown, &[0, 0]),
            Err(DecodeError::NoConverter {
                template: dtid::CGB_2,
                infonumber: 2751
            })
        );
    }

    #[test]
    fn preflight_values_become_parameters_of_their_device() {
        let d = build_topology(
            &reference_identification(),
            &reference_preflight(),
            &catalog(),
        );
        assert_eq!(d.values.get(&(180001, 1)), Some(&num(1)));
        assert_eq!(d.values.get(&(180002, 1)), Some(&num(3)));
        assert_eq!(d.values.get(&(220001, 0)), Some(&num(330)));
        assert_eq!(d.values.get(&(40001, 1)), Some(&num(8)));
        assert_eq!(d.values.len(), 4);
        // Info numbers without converter in the test catalog.
        let missing: Vec<(u32, u16)> = d
            .issues
            .iter()
            .filter_map(|i| match i {
                Issue::NoConverter {
                    template,
                    infonumber,
                } => Some((*template, *infonumber)),
                _ => None,
            })
            .collect();
        assert_eq!(
            missing,
            vec![
                (dtid::CGB_2, 2751),
                (dtid::CGB_2, 10804),
                (dtid::CGB_2, 10805),
                (dtid::BM_2, 10163),
                (dtid::BM_2, 10162),
                (dtid::BM_2, 10165),
                (dtid::BM_2, 10920),
                (dtid::BM_2, 10812),
                (dtid::BM_2, 10130),
            ]
        );
        assert!(d.topology.bm0_master);
    }

    #[test]
    fn preload_reads_skip_busconfig_values() {
        let d = build_topology(
            &reference_identification(),
            &reference_preflight(),
            &catalog(),
        );
        let reads: Vec<(u32, u8, u32, u8, Vec<u16>)> = d
            .preload
            .iter()
            .map(|r| {
                (
                    r.device.dtid,
                    r.device.index,
                    r.ptid,
                    r.read_bus_address,
                    r.telegrams.clone(),
                )
            })
            .collect();
        // 40001 is a busconfig value of the MM and is not read again. Telegrams are in
        // converter order (high word first).
        assert_eq!(
            reads,
            vec![
                (dtid::CGB_2, 1, 180010, 0x08, vec![10881, 10880]),
                (dtid::CGB_2, 1, 180011, 0x08, vec![10878]),
                (dtid::MM, 1, 40002, 0x51, vec![410]),
                (dtid::MK_BM_2, 1, 360001, 0x85, vec![9024]),
            ]
        );
        assert!(d.preload.iter().all(|r| r.gateway_field.is_none()));
    }

    #[test]
    fn preload_values_are_decoded_by_parameter() {
        let c = catalog();
        let d = build_topology(&reference_identification(), &reference_preflight(), &c);
        let serial = &d.preload[0];
        assert_eq!(
            decode_preload(&c, serial, &[0, 1, 0, 2]),
            Ok(Some(num(65538)))
        );
        let unknown = PreloadRead {
            ptid: 180099,
            ..serial.clone()
        };
        assert_eq!(
            decode_preload(&c, &unknown, &[0, 0]),
            Err(DecodeError::MissingConverter(180099))
        );
    }

    #[test]
    fn devices_without_template_are_reported() {
        let c = crate::detect::testing::catalog_without(dtid::MM);
        let d = build_topology(&reference_identification(), &reference_preflight(), &c);
        assert!(d.issues.contains(&Issue::NoTemplate(DeviceKey {
            dtid: dtid::MM,
            index: 1
        })));
        // The other devices are still read.
        assert_eq!(d.preload.len(), 3);
    }
}
