//! Conversion of the official client's data files into catalog entries, on small excerpts.

use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use wism_datagen::{
    condition_source, converters, devices, faults, mark_schematic, parameters, schematics, texts,
    views,
};
use wism_model::catalog::{ConverterSpec, DescriptorKind, ListOption};

const NS: &str = r#"xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:xsd="http://www.w3.org/2001/XMLSchema""#;

#[test]
fn device_templates() {
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<DeviceTemplateConfig {NS} Version="1"><DeviceTemplates>
  <DeviceTemplate DTID="180000" Name="CGB-2">
    <CustomerId>WOLF</CustomerId>
    <EnableEBus5InfoNumberTelegram>true</EnableEBus5InfoNumberTelegram>
    <HasOwnFaultMessageHistory>false</HasOwnFaultMessageHistory>
    <ParameterReferenceList>
      <ParameterReference PTID="180001" ExpertOnly="false" />
      <ParameterReference PTID="180002" Preload="true" />
      <ParameterReference PTID="300000" ExpertOnly="false" IsDependent="true" />
    </ParameterReferenceList>
  </DeviceTemplate>
</DeviceTemplates></DeviceTemplateConfig>"#
    );
    let d = &devices(&xml).unwrap()[0];
    assert_eq!(
        (
            d.dtid,
            d.name.as_str(),
            d.five_infonumbers,
            d.own_fault_history
        ),
        (180000, "CGB-2", true, false)
    );
    let refs: Vec<_> = d
        .parameters
        .iter()
        .map(|p| (p.ptid, p.expert_only, p.preload, p.dependent))
        .collect();
    assert_eq!(
        refs,
        vec![
            (180001, false, false, false),
            (180002, true, true, false),
            (300000, false, false, true)
        ]
    );
}

#[test]
fn parameter_descriptors() {
    let xml = format!(
        r#"<ParameterTemplateConfig {NS} Version="1"><ParameterList>
  <NumericParameterDescriptor PTID="10000">
    <Name>Tagtemperatur</Name><UnitName>°C</UnitName><App>true</App>
    <RemoveConditionId>C_12</RemoveConditionId><ReadOnlyConditionId>False</ReadOnlyConditionId>
    <InactiveConditionId>False</InactiveConditionId><Comment>A10</Comment>
    <MinValueCondition>5</MinValueCondition><MaxValueCondition>PTID[660538]</MaxValueCondition>
    <StepWidth>0.5</StepWidth><Decimals>1</Decimals><ControlType>NumericInput</ControlType>
    <Protocol>true</Protocol>
    <IDependOnPTIDs><int>180161</int><int>180162</int></IDependOnPTIDs>
  </NumericParameterDescriptor>
  <ListParameterDescriptor PTID="10002">
    <Name>Mischer</Name><RemoveConditionId>False</RemoveConditionId>
    <ReadOnlyConditionId>True</ReadOnlyConditionId><InactiveConditionId>False</InactiveConditionId>
    <DependentDefinitionId>#TimeTableView.Heizkreis</DependentDefinitionId>
    <ControlType>ComboBoxText</ControlType>
    <KeyValueList>64936;Geöffnet;2000;VL/RL &gt; Max;-1;Aus</KeyValueList>
  </ListParameterDescriptor>
  <OtherParameterDescriptor PTID="30000">
    <Name>Modulidentifikation</Name><RemoveConditionId>False</RemoveConditionId>
    <ReadOnlyConditionId>True</ReadOnlyConditionId><InactiveConditionId>False</InactiveConditionId>
    <ControlType>NO_DISPLAY</ControlType><NoDataPoint>true</NoDataPoint>
  </OtherParameterDescriptor>
  <TextParameterDescriptor PTID="190001">
    <Name>IP Adresse</Name><RemoveConditionId>False</RemoveConditionId>
    <ReadOnlyConditionId>True</ReadOnlyConditionId><InactiveConditionId>False</InactiveConditionId>
    <ControlType>IPInput</ControlType><MinValue>0</MinValue><MaxValue>40</MaxValue>
  </TextParameterDescriptor>
</ParameterList></ParameterTemplateConfig>"#
    );
    let order = r#"<ParameterOrderDB><Params><ParameterOrder PTID="10000" SortId="2947" /></Params></ParameterOrderDB>"#;
    let p = parameters(&xml, order).unwrap();
    assert_eq!(p.len(), 4);

    let n = &p[0];
    assert_eq!(
        (n.ptid, n.kind, n.name.as_str()),
        (10000, DescriptorKind::Numeric, "Tagtemperatur")
    );
    assert_eq!(n.unit.as_deref(), Some("°C"));
    assert_eq!(n.service_code.as_deref(), Some("A10"));
    assert_eq!(
        (n.min.as_deref(), n.max.as_deref()),
        (Some("5"), Some("PTID[660538]"))
    );
    assert_eq!((n.step, n.decimals), (Some(Decimal::new(5, 1)), Some(1)));
    assert_eq!(n.remove_condition, "C_12");
    assert!(n.app && n.protocol && !n.no_data_point);
    assert_eq!(n.depends_on, vec![180161, 180162]);
    assert_eq!(n.sort, Some(2947));

    let l = &p[1];
    assert_eq!(l.kind, DescriptorKind::List);
    assert_eq!(
        l.options,
        vec![
            ListOption {
                value: 64936,
                text: "Geöffnet".into()
            },
            ListOption {
                value: 2000,
                text: "VL/RL > Max".into()
            },
            ListOption {
                value: -1,
                text: "Aus".into()
            },
        ]
    );
    assert_eq!(
        l.dependent_definition.as_deref(),
        Some("#TimeTableView.Heizkreis")
    );
    assert_eq!(l.sort, None);

    assert_eq!(p[2].kind, DescriptorKind::Other);
    assert!(p[2].no_data_point);
    assert_eq!(p[3].kind, DescriptorKind::Text);
    assert_eq!(
        (p[3].min.as_deref(), p[3].max.as_deref()),
        (Some("0"), Some("40"))
    );
}

#[test]
fn malformed_option_lists_are_errors() {
    let xml = format!(
        r#"<ParameterTemplateConfig {NS}><ParameterList>
  <ListParameterDescriptor PTID="1"><Name>x</Name><RemoveConditionId>False</RemoveConditionId>
    <ReadOnlyConditionId>False</ReadOnlyConditionId><InactiveConditionId>False</InactiveConditionId>
    <ControlType>ComboBoxText</ControlType><KeyValueList>0;Aus;1</KeyValueList>
  </ListParameterDescriptor></ParameterList></ParameterTemplateConfig>"#
    );
    assert!(parameters(&xml, "<ParameterOrderDB/>").is_err());
}

#[test]
fn converter_templates() {
    let xml = format!(
        r#"<ConverterTemplateConfig {NS} Version="1"><ConverterTemplates>
  <NumericConverter16Template CTID="1"><TelegramNr>5</TelegramNr><Type>SS10</Type>
    <ServiceReadNumber>7</ServiceReadNumber><ServiceWriteNumber>8</ServiceWriteNumber></NumericConverter16Template>
  <NumericConverter16Template CTID="2"><TelegramNr>410</TelegramNr>
    <BusconfigProcessingType>Firmware</BusconfigProcessingType><Type>US</Type></NumericConverter16Template>
  <NumericConverter16Template CTID="3"><XMLName>dhcp-active</XMLName><Type>BOOL</Type></NumericConverter16Template>
  <NumericConverter32Template CTID="4"><Type>UINT32</Type><TelegramNrHigh>553</TelegramNrHigh><TelegramNrLow>552</TelegramNrLow></NumericConverter32Template>
  <BinaryReadOnlyConverterTemplate CTID="5"><TelegramNr>370</TelegramNr><Type>US</Type><OnValue>0</OnValue><Bitnumber>3</Bitnumber></BinaryReadOnlyConverterTemplate>
  <MixerStateConverterTemplate CTID="6"><Type>Mischer</Type><TelegramNrOpen>86</TelegramNrOpen><TelegramNrClose>87</TelegramNrClose></MixerStateConverterTemplate>
  <DateTimeConverterTemplate CTID="7"><Type>TIME_hh_mm_ss</Type><TelegramNumbers><unsignedShort>293</unsignedShort><unsignedShort>294</unsignedShort><unsignedShort>295</unsignedShort></TelegramNumbers></DateTimeConverterTemplate>
  <DateTimeConverterTemplate CTID="8"><Type>Date_DD_MM_YY</Type><TelegramNumbers><unsignedShort>296</unsignedShort><unsignedShort>297</unsignedShort><unsignedShort>298</unsignedShort></TelegramNumbers></DateTimeConverterTemplate>
  <BM2DateConverterTemplate CTID="9"><TelegramNr>10160</TelegramNr><Type>BM2Date</Type></BM2DateConverterTemplate>
  <BM2TimeConverterTemplate CTID="10"><TelegramNr>12060</TelegramNr><Type>BM2Time</Type></BM2TimeConverterTemplate>
  <SolarStatisticConverterTemplate CTID="11"><Type>SolarertragW_kW</Type><TelegramNumbers><unsignedShort>133</unsignedShort><unsignedShort>134</unsignedShort></TelegramNumbers></SolarStatisticConverterTemplate>
  <TimespanConverterTemplate CTID="12"><Type>TIMESPAN_DD_HH_MM</Type><TelegramNumbers><unsignedShort>1</unsignedShort><unsignedShort>2</unsignedShort><unsignedShort>3</unsignedShort></TelegramNumbers></TimespanConverterTemplate>
  <TimeprogConverterTemplate CTID="13"><Type>TIMEPROG</Type><TelegramNumbers><unsignedShort>5248</unsignedShort></TelegramNumbers></TimeprogConverterTemplate>
  <UnicodeTextConverter CTID="14"><Type>UnicodeWithSpecialNull</Type><TelegramNumbers><unsignedShort>10838</unsignedShort><unsignedShort>10839</unsignedShort></TelegramNumbers></UnicodeTextConverter>
  <NullConverterTemplate CTID="15"><XMLName>ip-address</XMLName><Type>STRING</Type><IntervalSec>0</IntervalSec></NullConverterTemplate>
  <ModbusNumericConverterTemplate CTID="16"><DatapointAddress>1</DatapointAddress></ModbusNumericConverterTemplate>
  <BinaryReadOnlyConverterTemplate CTID="17"><TelegramNr>370</TelegramNr><Type>US</Type><Bitnumber>2</Bitnumber></BinaryReadOnlyConverterTemplate>
</ConverterTemplates></ConverterTemplateConfig>"#
    );
    let c = converters(&xml).unwrap();
    let spec = |ctid: u32| c.iter().find(|c| c.ctid == ctid).unwrap().spec.clone();
    assert_eq!(
        spec(1),
        ConverterSpec::Numeric16 {
            telegram: 5,
            format: "SS10".into()
        }
    );
    assert_eq!((c[0].service_read, c[0].service_write), (Some(7), Some(8)));
    assert_eq!(c[1].processing.as_deref(), Some("Firmware"));
    assert_eq!(
        spec(3),
        ConverterSpec::Gateway {
            field: "dhcp-active".into(),
            format: "BOOL".into()
        }
    );
    assert_eq!(
        spec(4),
        ConverterSpec::Numeric32 {
            low: 552,
            high: 553
        }
    );
    assert_eq!(
        spec(5),
        ConverterSpec::Bit {
            telegram: 370,
            bit: Some(3),
            on_value: 0,
            format: "US".into()
        }
    );
    assert_eq!(
        spec(6),
        ConverterSpec::Mixer {
            open: 86,
            close: 87
        }
    );
    assert_eq!(
        spec(7),
        ConverterSpec::Time {
            telegrams: vec![293, 294, 295]
        }
    );
    assert_eq!(
        spec(8),
        ConverterSpec::Date {
            telegrams: vec![296, 297, 298]
        }
    );
    assert_eq!(spec(9), ConverterSpec::Bm2Date { telegram: 10160 });
    assert_eq!(spec(10), ConverterSpec::Bm2Time { telegram: 12060 });
    assert_eq!(
        spec(11),
        ConverterSpec::SolarStatistic {
            telegrams: vec![133, 134]
        }
    );
    assert_eq!(
        spec(12),
        ConverterSpec::Timespan {
            telegrams: vec![1, 2, 3]
        }
    );
    assert_eq!(
        spec(13),
        ConverterSpec::Timeprog {
            telegrams: vec![5248]
        }
    );
    assert_eq!(
        spec(14),
        ConverterSpec::UnicodeText {
            telegrams: vec![10838, 10839]
        }
    );
    assert_eq!(
        spec(15),
        ConverterSpec::Gateway {
            field: "ip-address".into(),
            format: "STRING".into()
        }
    );
    assert_eq!(
        spec(16),
        ConverterSpec::Unsupported {
            template: "ModbusNumericConverterTemplate".into()
        }
    );
    // OnValue defaults to 1
    assert_eq!(
        spec(17),
        ConverterSpec::Bit {
            telegram: 370,
            bit: Some(2),
            on_value: 1,
            format: "US".into()
        }
    );
}

/// The plant schematic per device template: the parameters at its ports in any
/// configuration. Ports without a parameter (`-1`) and never shown (`False`) are left out.
#[test]
fn schematic_views() {
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<SchemaViewConfig {NS} Version="1"><SchemaViews>
  <SchemaViewTemplate DTID="40000" DeviceName="MM">
    <ConfigPTID>-1</ConfigPTID><ViewType>SchemaView</ViewType>
    <Configurations>
      <Configuration><ConfigIndex>0</ConfigIndex><ConfigName>1</ConfigName>
        <ConfigDesc>Mischerkreis</ConfigDesc><ImageName>a.png</ImageName>
        <Parameters>
          <PDescDTO ChooseCondition="True"><PortName>VF</PortName><PortDesc>VF</PortDesc><PTID>40027</PTID></PDescDTO>
          <PDescDTO ChooseCondition="True"><PortName>MaxTh</PortName><PortDesc>MaxTh</PortDesc><PTID>-1</PTID></PDescDTO>
        </Parameters>
      </Configuration>
      <Configuration><ConfigIndex>1</ConfigIndex><ConfigName>2</ConfigName>
        <ConfigDesc>Speicher</ConfigDesc><ImageName>b.png</ImageName>
        <Parameters>
          <PDescDTO ChooseCondition="C_2771"><PortName>A1</PortName><PortDesc>SPLP</PortDesc><PTID>40003</PTID></PDescDTO>
          <PDescDTO ChooseCondition="False"><PortName>E1</PortName><PortDesc>SPF</PortDesc><PTID>40024</PTID></PDescDTO>
          <PDescDTO ChooseCondition="True"><PortName>VF</PortName><PortDesc>VF</PortDesc><PTID>40027</PTID></PDescDTO>
        </Parameters>
      </Configuration>
    </Configurations>
  </SchemaViewTemplate>
  <SvgPluginViewTemplate DTID="660000" DeviceName="WRS-K"><ViewType>SVGPluginView</ViewType></SvgPluginViewTemplate>
</SchemaViews></SchemaViewConfig>"#
    );
    let s = schematics(&xml).unwrap();
    assert_eq!(
        s,
        BTreeMap::from([(40000, BTreeSet::from([40003, 40027]))])
    );

    let device = format!(
        r#"<DeviceTemplateConfig {NS} Version="1"><DeviceTemplates>
  <DeviceTemplate DTID="40000" Name="MM"><ParameterReferenceList>
    <ParameterReference PTID="40027" />
    <ParameterReference PTID="40001" />
    <ParameterReference PTID="40003" IsDependent="true" />
  </ParameterReferenceList></DeviceTemplate>
</DeviceTemplates></DeviceTemplateConfig>"#
    );
    let mut d = devices(&device).unwrap();
    mark_schematic(&mut d, &s);
    // values of other devices that a template shows (dependent) are not its own
    let marked: Vec<_> = d[0]
        .parameters
        .iter()
        .map(|p| (p.ptid, p.schematic))
        .collect();
    assert_eq!(marked, [(40027, true), (40001, false), (40003, false)]);
}

#[test]
fn view_templates() {
    let xml = format!(
        r#"<GuiTemplateConfig {NS} Version="0"><ViewTemplates>
  <ViewTemplate Id="Fachmann_BM0">
    <TabName>Mischerkreis #MMX#</TabName><SortId>-1</SortId><GroupName>Anzeigewerte</GroupName>
    <MenuEntry Name="Fachmann"><SubMenuEntry Name="Kaskadenmodul KM"><SubMenuEntry Name="Bedienmodul BM1" /></SubMenuEntry></MenuEntry>
    <ViewType>GridView</ViewType><IsExpertView>true</IsExpertView><MenuIconName>x.png</MenuIconName>
    <GroupNameEditableType>HeatCircle</GroupNameEditableType>
    <ParameterReference ParameterDescriptorId="340043" DTID="340000" ChooseConditionId="True" ReadOnlyConditionId="C_0" />
  </ViewTemplate>
</ViewTemplates></GuiTemplateConfig>"#
    );
    let v = &views(&xml).unwrap()[0];
    assert_eq!(
        (
            v.id.as_str(),
            v.tab.as_str(),
            v.group.as_str(),
            v.menu.as_str()
        ),
        (
            "Fachmann_BM0",
            "Mischerkreis #MMX#",
            "Anzeigewerte",
            "Fachmann"
        )
    );
    assert_eq!(
        v.sub_menu.as_deref(),
        Some("Kaskadenmodul KM/Bedienmodul BM1")
    );
    assert_eq!((v.sort, v.expert), (-1, true));
    assert_eq!(v.group_editable.as_deref(), Some("HeatCircle"));
    assert_eq!(
        (
            v.refs[0].ptid,
            v.refs[0].dtid,
            v.refs[0].choose.as_str(),
            v.refs[0].read_only.as_str()
        ),
        (340043, 340000, "True", "C_0")
    );
}

#[test]
fn fault_messages() {
    let xml = format!(
        r#"<FaultMessageConfig {NS} Version="1"><FaultMessages>
  <FaultMessage faultMessageTemplateId="4" code="3" dtids="250000 180000" text="dt-Vorlauf-Rücklauf Drift" />
</FaultMessages></FaultMessageConfig>"#
    );
    let f = &faults(&xml).unwrap()[0];
    assert_eq!(
        (f.id, f.code, f.dtids.clone(), f.text.as_str()),
        (4, 3, vec![250000, 180000], "dt-Vorlauf-Rücklauf Drift")
    );
}

#[test]
fn translations_for_wanted_texts_with_iso_codes() {
    let xml = format!(
        r#"<TextTable {NS} Version="0"><TableEntries>
  <TextTableEntry><Source>SystemConfig</Source><DEU>Tagtemperatur</DEU><GBR>Day temperature</GBR><FRA>Température jour</FRA><CHN>白天温度</CHN><TUR></TUR></TextTableEntry>
  <TextTableEntry><Source>CSharpCode</Source><DEU>$Fehler$</DEU><GBR>$Error$</GBR></TextTableEntry>
  <TextTableEntry><Source>SystemConfig</Source><DEU>Unbenutzt</DEU><GBR>Unused</GBR></TextTableEntry>
</TableEntries></TextTable>"#
    );
    let wanted: BTreeSet<String> = ["Tagtemperatur", "Fehler"].map(String::from).into();
    let t = texts(&xml, &wanted).unwrap();
    let expected: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::from([
        (
            "Fehler".into(),
            BTreeMap::from([("en".into(), "Error".into())]),
        ),
        (
            "Tagtemperatur".into(),
            BTreeMap::from([
                ("en".into(), "Day temperature".into()),
                ("fr".into(), "Température jour".into()),
                ("zh".into(), "白天温度".into()),
            ]),
        ),
    ]);
    assert_eq!(t, expected);
}

#[test]
fn condition_sources() {
    let cs = "using System.Collections.Generic;\n\nnamespace LuCon.Common.ConditionService;\n\npublic class C_650 : ICondition\n{\n\tpublic bool Met(IBusconfig Busconfig, IUser User, IThis This, GetValueDelegate resolveValueFunc)\n\t{\n\t\tif (Busconfig.HasMK(1) && (!Busconfig.HasBM(1)))\n\t\t{\n\t\t\treturn true;\n\t\t}\n\t\treturn false;\n\t}\n}\n";
    assert_eq!(
        condition_source(cs).unwrap(),
        "Busconfig.HasMK(1) && (!Busconfig.HasBM(1))"
    );
    assert!(condition_source("public class X {}").is_err());
}

#[test]
fn nibble_converters() {
    let xml = format!(
        r#"<ConverterTemplateConfig {NS}><ConverterTemplates>
  <READONLY_Bit0to3ConverterTemplate CTID="1"><TelegramNr>101</TelegramNr><Type>READONLY_Bit0to3</Type></READONLY_Bit0to3ConverterTemplate>
  <READONLY_Bit4to7ConverterTemplate CTID="2"><TelegramNr>101</TelegramNr><Type>READONLY_Bit4to7</Type></READONLY_Bit4to7ConverterTemplate>
</ConverterTemplates></ConverterTemplateConfig>"#
    );
    let c = converters(&xml).unwrap();
    assert_eq!(
        c[0].spec,
        ConverterSpec::Numeric16 {
            telegram: 101,
            format: "READONLY_Bit0to3".into()
        }
    );
    assert_eq!(
        c[1].spec,
        ConverterSpec::Numeric16 {
            telegram: 101,
            format: "READONLY_Bit4to7".into()
        }
    );
}

#[test]
fn binary_converters_keep_width_and_optional_bit() {
    let xml = format!(
        r#"<ConverterTemplateConfig {NS}><ConverterTemplates>
  <BinaryReadOnlyConverterTemplate CTID="1"><TelegramNr>7</TelegramNr><Type>UC</Type><OnValue>3</OnValue></BinaryReadOnlyConverterTemplate>
</ConverterTemplates></ConverterTemplateConfig>"#
    );
    let c = converters(&xml).unwrap();
    assert_eq!(
        c[0].spec,
        ConverterSpec::Bit {
            telegram: 7,
            bit: None,
            on_value: 3,
            format: "UC".into()
        }
    );
}

#[test]
fn telegram_lists_are_sorted_like_the_official_client_does() {
    let xml = format!(
        r#"<ConverterTemplateConfig {NS}><ConverterTemplates>
  <SolarStatisticConverterTemplate CTID="1"><Type>SolarertragW_kW</Type><TelegramNumbers><unsignedShort>134</unsignedShort><unsignedShort>133</unsignedShort></TelegramNumbers></SolarStatisticConverterTemplate>
  <MixerStateConverterTemplate CTID="2"><Type>Mischer</Type><TelegramNrOpen>87</TelegramNrOpen><TelegramNrClose>86</TelegramNrClose></MixerStateConverterTemplate>
</ConverterTemplates></ConverterTemplateConfig>"#
    );
    let c = converters(&xml).unwrap();
    assert_eq!(
        c[0].spec,
        ConverterSpec::SolarStatistic {
            telegrams: vec![133, 134]
        }
    );
    // fields with a meaning keep their meaning
    assert_eq!(
        c[1].spec,
        ConverterSpec::Mixer {
            open: 87,
            close: 86
        }
    );
}

#[test]
fn condition_sources_must_have_the_expected_shape() {
    let wrap = |body: &str| {
        format!(
            "public class C_1 : ICondition\n{{\n\tpublic bool Met(IBusconfig Busconfig, IUser User, IThis This, GetValueDelegate resolveValueFunc)\n\t{{\n{body}\n\t}}\n}}\n"
        )
    };
    // inverted branches would silently negate the condition
    assert!(
        condition_source(&wrap(
            "\t\tif (Busconfig.HasHK())\n\t\t{\n\t\t\treturn false;\n\t\t}\n\t\treturn true;"
        ))
        .is_err()
    );
    // anything before the if is unexpected
    assert!(condition_source(&wrap("\t\tvar x = 1;\n\t\tif (Busconfig.HasHK())\n\t\t{\n\t\t\treturn true;\n\t\t}\n\t\treturn false;")).is_err());
    // an if after the method must not be picked up
    assert!(
        condition_source(
            "public bool Met()\n\t{\n\t\treturn true;\n\t}\n\tvoid X() { if (a) { } }"
        )
        .is_err()
    );
    assert_eq!(
        condition_source(&wrap(
            "\t\tif (Busconfig.HasHK())\n\t\t{\n\t\t\treturn true;\n\t\t}\n\t\treturn false;"
        ))
        .unwrap(),
        "Busconfig.HasHK()"
    );
}
