//! What the fork reads of the conditional formats comes back on a save, and what it does not
//! model comes back as it was.

use std::io::{Cursor, Read};

use ironcalc_base::cf_types::CfRule;
use ironcalc_base::Model;

use super::util::{fixtures_dir, load_fixture, part, roundtrip, save_bytes};
use crate::import::load_from_xlsx_bytes;

fn sheet_parts(bytes: &[u8]) -> Vec<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut names: Vec<String> = archive
        .file_names()
        .filter_map(|n| n.ok().map(|n| n.to_string()))
        .filter(|n| n.starts_with("xl/worksheets/sheet") && n.ends_with(".xml"))
        .collect();
    names.sort();
    names
        .iter()
        .map(|n| {
            let mut text = String::new();
            archive
                .by_name(n)
                .unwrap()
                .read_to_string(&mut text)
                .unwrap();
            text
        })
        .collect()
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let pattern = format!(" {name}=\"");
    let start = tag.find(&pattern)? + pattern.len();
    let end = tag[start..].find('"')?;
    Some(tag[start..start + end].to_string())
}

/// (type, priority, stopIfTrue) of the `cfRule` elements of the main part
fn main_rules(sheets: &[String]) -> Vec<(String, String, String)> {
    let mut rules = vec![];
    for xml in sheets {
        let mut rest = xml.as_str();
        while let Some(i) = rest.find("<cfRule ") {
            rest = &rest[i + 1..];
            let tag = &rest[..rest.find('>').unwrap()];
            rules.push((
                attribute(tag, "type").unwrap_or_default(),
                attribute(tag, "priority").unwrap_or_default(),
                attribute(tag, "stopIfTrue").unwrap_or_default(),
            ));
        }
    }
    rules.sort();
    rules
}

/// The text of the `x14:cfRule` elements
fn x14_rules(sheets: &[String]) -> Vec<String> {
    let mut rules = vec![];
    for xml in sheets {
        let mut rest = xml.as_str();
        while let Some(i) = rest.find("<x14:cfRule") {
            rest = &rest[i..];
            let end = rest
                .find("</x14:cfRule>")
                .map(|e| e + "</x14:cfRule>".len())
                .unwrap();
            rules.push(rest[..end].to_string());
            rest = &rest[end..];
        }
    }
    rules.sort();
    rules
}

fn files() -> Vec<std::path::PathBuf> {
    let Some(dir) = fixtures_dir() else {
        return vec![];
    };
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "xlsx"))
        .collect();
    files.sort();
    files
}

#[test]
fn every_fixture_with_rules_keeps_them() {
    let mut checked = 0;
    for path in files() {
        let original = std::fs::read(&path).unwrap();
        let before = sheet_parts(&original);
        let rules = main_rules(&before);
        let x14 = x14_rules(&before);
        if rules.is_empty() && x14.is_empty() {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        let model = load_fixture(&name).unwrap();
        let saved = save_bytes(&model);
        let after = sheet_parts(&saved);
        assert_eq!(main_rules(&after), rules, "{name}");
        assert_eq!(x14_rules(&after), x14, "{name}");
        // And once more through the fork
        let again = roundtrip(&model);
        let counts = |m: &Model| -> Vec<usize> {
            m.workbook
                .worksheets
                .iter()
                .map(|w| w.conditional_formatting.len())
                .collect()
        };
        assert_eq!(counts(&again), counts(&model), "{name}");
        checked += 1;
    }
    if fixtures_dir().is_some() {
        assert!(checked >= 9, "{checked}");
    }
}

fn patched(extra_main: &str, extra_x14: &str) -> Vec<u8> {
    use std::io::Write;
    let mut model = Model::new_empty("m", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 1, "1".to_string()).unwrap();
    let bytes = save_bytes(&model);
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).unwrap();
        let name = file.name().unwrap().to_string();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            let mut xml = String::from_utf8(data).unwrap();
            let ext = if extra_x14.is_empty() {
                String::new()
            } else {
                format!(
                    r#"<extLst><ext uri="{{78C0D931-6437-407d-A8EE-F0AAD7539E65}}" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><x14:conditionalFormattings>{extra_x14}</x14:conditionalFormattings></ext></extLst>"#
                )
            };
            xml = xml.replace("</worksheet>", &format!("{extra_main}{ext}</worksheet>"));
            data = xml.into_bytes();
        }
        out.start_file::<_, ()>(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        out.write_all(&data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

const UNKNOWN: &str = r#"<cfRule type="futureKind" priority="2" stopIfTrue="1" extra="a &amp; b"><formula>A1&gt;1</formula><x:thing xmlns:x="urn:x" k="v"/></cfRule>"#;
const X14_UNKNOWN: &str = r#"<x14:conditionalFormatting xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:cfRule type="futureX14" priority="1" id="{11111111-0000-0000-0000-000000000000}"><xm:f>A1</xm:f><x14:thing a="b"/></x14:cfRule><xm:sqref>C3:C6</xm:sqref></x14:conditionalFormatting>"#;

#[test]
fn unknown_rules_come_back_unchanged() {
    let bytes = patched(
        &format!(r#"<conditionalFormatting sqref="B2:B5">{UNKNOWN}</conditionalFormatting>"#),
        X14_UNKNOWN,
    );
    let workbook = load_from_xlsx_bytes(&bytes, "m", "en", "UTC").unwrap();
    let model = Model::from_workbook(workbook, "en").unwrap();
    let rules = &model.workbook.worksheets[0].conditional_formatting;
    assert_eq!(rules.len(), 2);
    assert!(matches!(
        rules[0].cf_rule,
        CfRule::Unsupported { x14: false, .. }
    ));
    assert!(matches!(
        rules[1].cf_rule,
        CfRule::Unsupported { x14: true, .. }
    ));
    assert_eq!(rules[0].range, "B2:B5");
    assert_eq!(rules[1].range, "C3:C6");

    let saved = save_bytes(&model);
    let xml = part(&saved, "xl/worksheets/sheet1.xml");
    // The text of the rules, with the priority they had
    assert!(xml.contains(UNKNOWN), "{xml}");
    assert!(xml.contains(r#"sqref="B2:B5""#));
    assert!(xml.contains(&X14_UNKNOWN.replace("<x14:conditionalFormatting xmlns:xm=\"http://schemas.microsoft.com/office/excel/2006/main\">", "")
        .replace("<xm:sqref>C3:C6</xm:sqref></x14:conditionalFormatting>", "")), "{xml}");
    assert!(xml.contains("<xm:sqref>C3:C6</xm:sqref>"));
    // and they are still the same after another round
    let again = roundtrip(&model);
    assert_eq!(
        again.workbook.worksheets[0].conditional_formatting,
        model.workbook.worksheets[0].conditional_formatting
    );
}

#[test]
fn unknown_rules_move_with_their_cells() {
    let bytes = patched(
        &format!(r#"<conditionalFormatting sqref="B2:B5">{UNKNOWN}</conditionalFormatting>"#),
        X14_UNKNOWN,
    );
    let workbook = load_from_xlsx_bytes(&bytes, "m", "en", "UTC").unwrap();
    let mut model =
        ironcalc_base::UserModel::from_model(Model::from_workbook(workbook, "en").unwrap());
    model.insert_rows(0, 1, 2).unwrap();
    model.delete_columns(0, 1, 1).unwrap();
    let saved = save_bytes(model.get_model());
    let xml = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(xml.contains(r#"sqref="A4:A7""#), "{xml}");
    assert!(xml.contains("<xm:sqref>B5:B8</xm:sqref>"), "{xml}");
    model.undo().unwrap();
    model.undo().unwrap();
    let saved = save_bytes(model.get_model());
    let xml = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(xml.contains(r#"sqref="B2:B5""#), "{xml}");
}

#[test]
fn an_edited_rule_is_written_from_the_model() {
    use ironcalc_base::cf_types::{CfRuleInput, Cfvo};
    let Some(model) = load_fixture("cf_tests.xlsx") else {
        return;
    };
    let mut m = ironcalc_base::UserModel::from_model(model);
    let list = m.get_conditional_formatting_list(0).unwrap();
    let bar = list
        .iter()
        .find(|v| matches!(v.cf_rule, CfRule::DataBar { .. }))
        .expect("a data bar");
    let (index, range) = (bar.index as u32, bar.range.clone());
    let before = x14_rules(&sheet_parts(&save_bytes(m.get_model())));
    m.update_conditional_formatting(
        0,
        index,
        &range,
        CfRuleInput::DataBar {
            min: Some(Cfvo::Min),
            max: Some(Cfvo::Max),
            positive_color: ironcalc_base::types::Color::Rgb("#123456".to_string()),
            negative_color: ironcalc_base::types::Color::Rgb("#654321".to_string()),
            is_gradient: false,
            show_value: true,
        },
    )
    .unwrap();
    let edited = x14_rules(&sheet_parts(&save_bytes(m.get_model())));
    assert_ne!(edited, before);
    // Undo: the rule is the one of the file again, and so is its text
    m.undo().unwrap();
    assert_eq!(x14_rules(&sheet_parts(&save_bytes(m.get_model()))), before);
}
