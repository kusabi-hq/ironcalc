use ironcalc_base::types::OutlineState;
use ironcalc_base::UserModel;

use super::util::{load_fixture, part, roundtrip, save_bytes};

fn grouped_model() -> UserModel<'static> {
    let mut m = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    m.set_user_input(0, 1, 1, "x").unwrap();
    m.group_rows(0, 2, 9).unwrap();
    m.group_rows(0, 4, 6).unwrap();
    m.collapse_rows(0, 7).unwrap();
    m.group_columns(0, 3, 5).unwrap();
    m.group_columns(0, 4, 4).unwrap();
    m.collapse_columns(0, 6).unwrap();
    m.set_outline_summary(0, false, false).unwrap();
    m
}

type Outline = (
    Vec<(i32, OutlineState)>,
    Vec<(i32, OutlineState)>,
    bool,
    bool,
);

fn outline(model: &ironcalc_base::Model) -> Outline {
    let ws = &model.workbook.worksheets[0];
    let rows = (1..=40)
        .map(|r| (r, ws.get_row_outline(r)))
        .filter(|(_, s)| *s != OutlineState::default())
        .collect();
    let cols = (1..=40)
        .map(|c| (c, ws.get_column_outline(c)))
        .filter(|(_, s)| *s != OutlineState::default())
        .collect();
    (
        rows,
        cols,
        ws.outline_summary_below,
        ws.outline_summary_right,
    )
}

#[test]
fn grouping_is_saved_and_read_back() {
    let m = grouped_model();
    let before = outline(m.get_model());
    assert!(!before.0.is_empty() && !before.1.is_empty());
    let bytes = save_bytes(m.get_model());
    let xml = part(&bytes, "xl/worksheets/sheet1.xml");
    assert!(xml.contains("outlineLevelRow=\"2\""), "{xml}");
    assert!(xml.contains("outlineLevelCol=\"2\""), "{xml}");
    assert!(
        xml.contains("<outlinePr summaryBelow=\"0\" summaryRight=\"0\"/>"),
        "{xml}"
    );
    assert!(xml.contains("outlineLevel=\"2\""));
    assert!(xml.contains("collapsed=\"1\""));
    let again = roundtrip(m.get_model());
    assert_eq!(outline(&again), before);
    // and a second time, the file is stable
    assert_eq!(outline(&roundtrip(&again)), before);
}

#[test]
fn default_summary_writes_no_outline_pr() {
    let mut m = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    m.group_rows(0, 2, 3).unwrap();
    let xml = part(&save_bytes(m.get_model()), "xl/worksheets/sheet1.xml");
    assert!(!xml.contains("outlinePr"));
    assert!(
        xml.contains("<sheetFormatPr defaultRowHeight=\"15\" outlineLevelRow=\"1\"/>"),
        "{xml}"
    );
}

#[test]
fn fixtures_with_outline_attributes_round_trip() {
    for name in [
        "libreoffice_888_example.xlsx",
        "poi_picture-and-shape-same-size.xlsx",
    ] {
        let Some(model) = load_fixture(name) else {
            eprintln!("fixtures not found, skipping {name}");
            return;
        };
        let again = roundtrip(&model);
        for (a, b) in model
            .workbook
            .worksheets
            .iter()
            .zip(&again.workbook.worksheets)
        {
            assert_eq!(a.rows.len(), b.rows.len(), "{name}");
            for (x, y) in a.rows.iter().zip(&b.rows) {
                assert_eq!(
                    (x.r, x.outline_level, x.collapsed, x.hidden),
                    (y.r, y.outline_level, y.collapsed, y.hidden),
                    "{name}"
                );
            }
            let flat = |ws: &ironcalc_base::types::Worksheet| -> Vec<(i32, u8, bool, bool)> {
                (1..=40)
                    .map(|c| {
                        let s = ws.get_column_outline(c);
                        (c, s.level, s.collapsed, s.hidden)
                    })
                    .collect()
            };
            assert_eq!(flat(a), flat(b), "{name}");
            assert_eq!(a.outline_summary_below, b.outline_summary_below);
            assert_eq!(a.outline_summary_right, b.outline_summary_right);
        }
    }
}

/// An Excel file written by hand: levels, collapsed flags and hidden rows survive
#[test]
fn a_file_with_levels_keeps_them() {
    let m = grouped_model();
    let again = roundtrip(m.get_model());
    let ws = &again.workbook.worksheets[0];
    assert_eq!(ws.get_row_outline(5).level, 2);
    assert!(ws.get_row_outline(5).hidden);
    assert!(ws.get_row_outline(7).collapsed);
    assert!(ws.get_column_outline(6).collapsed);
    assert!(ws.get_column_outline(4).hidden);
}
