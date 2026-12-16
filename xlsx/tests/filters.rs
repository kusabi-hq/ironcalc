#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

//! A sheet's `<autoFilter>` and `<sortState>` survive a save and a load, and the filter has
//! its hidden name `_xlnm._FilterDatabase`. A table's own filter stays with the table.

use std::io::{Cursor, Read};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx;
use ironcalc_base::types::{
    AutoFilter, CustomFilter, DateGroup, DateGrouping, DynamicFilterKind, FilterColumn,
    FilterCriteria, FilterOperator, SortCondition, SortState,
};
use ironcalc_base::Model;

fn part(bytes: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    out
}

fn column(id: u32, criteria: FilterCriteria) -> FilterColumn {
    FilterColumn {
        column_id: id,
        hidden_button: false,
        criteria: Some(criteria),
        extension_xml: None,
    }
}

fn write(model: &Model) -> Vec<u8> {
    save_xlsx_to_writer(model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner()
}

fn read(bytes: &[u8]) -> Model<'static> {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!("filters_test_{}_{n}.xlsx", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let model = load_from_xlsx(path.to_str().unwrap(), "en", "UTC", "en").unwrap();
    std::fs::remove_file(&path).unwrap();
    model
}

fn all_criteria() -> Vec<FilterColumn> {
    let mut columns = vec![
        column(
            0,
            FilterCriteria::Values {
                values: vec!["Berlin".into(), "a & <b>".into()],
                blank: true,
                date_groups: vec![DateGroup {
                    year: 2026,
                    month: Some(3),
                    day: Some(14),
                    hour: None,
                    minute: None,
                    second: None,
                    grouping: DateGrouping::Day,
                }],
            },
        ),
        column(
            1,
            FilterCriteria::Custom {
                first: CustomFilter {
                    operator: FilterOperator::GreaterThan,
                    value: "5".into(),
                },
                second: Some((
                    true,
                    CustomFilter {
                        operator: FilterOperator::LessThanOrEqual,
                        value: "10".into(),
                    },
                )),
            },
        ),
        column(
            2,
            FilterCriteria::Custom {
                first: CustomFilter {
                    operator: FilterOperator::Equal,
                    value: "ab*".into(),
                },
                second: Some((
                    false,
                    CustomFilter {
                        operator: FilterOperator::NotEqual,
                        value: "*x*".into(),
                    },
                )),
            },
        ),
        column(
            3,
            FilterCriteria::Top10 {
                top: false,
                percent: true,
                value: 25.0,
            },
        ),
        column(
            4,
            FilterCriteria::Color {
                cell_color: false,
                dxf_id: Some(2),
            },
        ),
        FilterColumn {
            column_id: 5,
            hidden_button: true,
            criteria: None,
            extension_xml: None,
        },
    ];
    use DynamicFilterKind::*;
    let kinds = [
        AboveAverage,
        BelowAverage,
        Tomorrow,
        Today,
        Yesterday,
        NextWeek,
        ThisWeek,
        LastWeek,
        NextMonth,
        ThisMonth,
        LastMonth,
        NextQuarter,
        ThisQuarter,
        LastQuarter,
        NextYear,
        ThisYear,
        LastYear,
        YearToDate,
        Quarter(1),
        Quarter(4),
        Month(1),
        Month(12),
    ];
    for (i, kind) in kinds.into_iter().enumerate() {
        columns.push(column(
            6 + i as u32,
            FilterCriteria::Dynamic {
                kind,
                value: if i == 0 { Some(12.5) } else { None },
                max_value: if i == 3 { Some(46000.0) } else { None },
            },
        ));
    }
    columns
}

fn sort_state() -> SortState {
    SortState {
        reference: "A2:D20".into(),
        column_sort: false,
        case_sensitive: true,
        conditions: vec![
            SortCondition {
                reference: "B2:B20".into(),
                descending: true,
                sort_by: "value".into(),
                custom_list: None,
                dxf_id: None,
                icon_set: None,
                icon_id: None,
            },
            SortCondition {
                reference: "A2:A20".into(),
                descending: false,
                sort_by: "cellColor".into(),
                custom_list: None,
                dxf_id: Some(1),
                icon_set: None,
                icon_id: None,
            },
        ],
        extension_xml: None,
    }
}

#[test]
fn every_kind_of_criterion_reads_back_equal() {
    let mut model = Model::new_empty("model", "en", "UTC", "en").unwrap();
    model.new_sheet();
    model.workbook.worksheets[1].name = "Mein Blatt".to_string();
    let filter = AutoFilter {
        reference: "A1:Z20".into(),
        columns: all_criteria(),
        sort_state: Some(sort_state()),
        extension_xml: None,
    };
    model.workbook.worksheets[0].auto_filter = Some(filter.clone());
    model.workbook.worksheets[1].auto_filter = Some(AutoFilter {
        reference: "B2:C9".into(),
        ..Default::default()
    });
    model.workbook.worksheets[1].sort_state = Some(sort_state());

    let bytes = write(&model);
    let reloaded = read(&bytes);
    assert_eq!(reloaded.workbook.worksheets[0].auto_filter, Some(filter));
    assert_eq!(
        reloaded.workbook.worksheets[1]
            .auto_filter
            .as_ref()
            .unwrap()
            .reference,
        "B2:C9"
    );
    assert_eq!(
        reloaded.workbook.worksheets[1].sort_state,
        Some(sort_state())
    );
    assert_eq!(reloaded.workbook.worksheets[0].sort_state, None);

    // The hidden name, one for each sheet with a filter, and not a name the user sees
    let workbook_xml = part(&bytes, "xl/workbook.xml").replace("&apos;", "'");
    assert!(workbook_xml.contains(
        "<definedName name=\"_xlnm._FilterDatabase\" localSheetId=\"0\" hidden=\"1\">Sheet1!$A$1:$Z$20</definedName>"
    ));
    assert!(workbook_xml.contains(
        "<definedName name=\"_xlnm._FilterDatabase\" localSheetId=\"1\" hidden=\"1\">'Mein Blatt'!$B$2:$C$9</definedName>"
    ));
    assert!(reloaded.workbook.defined_names.is_empty());

    // The order of the elements of the worksheet
    let sheet_xml = part(&bytes, "xl/worksheets/sheet2.xml");
    let at = |tag: &str| sheet_xml.find(tag).unwrap();
    assert!(at("</sheetData>") < at("<autoFilter"));
    assert!(at("<autoFilter") < at("<sortState"));
}

#[test]
fn a_second_round_gives_the_same_bytes_for_the_sheet() {
    let mut model = Model::new_empty("model", "en", "UTC", "en").unwrap();
    model.workbook.worksheets[0].auto_filter = Some(AutoFilter {
        reference: "A1:Z20".into(),
        columns: all_criteria(),
        sort_state: Some(sort_state()),
        extension_xml: None,
    });
    let first = write(&model);
    let second = write(&read(&first));
    assert_eq!(
        part(&first, "xl/worksheets/sheet1.xml"),
        part(&second, "xl/worksheets/sheet1.xml")
    );
}

#[test]
fn a_tables_filter_stays_with_the_table() {
    let model = load_from_xlsx("tests/calc_test_no_export/tables.xlsx", "en", "UTC", "en").unwrap();
    assert!(!model.workbook.tables.is_empty());
    for sheet in &model.workbook.worksheets {
        assert!(sheet.auto_filter.is_none(), "{}", sheet.name);
    }
    let bytes = write(&model);
    let reloaded = read(&bytes);
    assert_eq!(reloaded.workbook.tables.len(), model.workbook.tables.len());
    // No hidden name for a table
    assert!(!part(&bytes, "xl/workbook.xml").contains("_FilterDatabase"));
}

#[test]
fn no_filter_no_elements() {
    let model = Model::new_empty("model", "en", "UTC", "en").unwrap();
    let bytes = write(&model);
    let sheet = part(&bytes, "xl/worksheets/sheet1.xml");
    assert!(!sheet.contains("autoFilter") && !sheet.contains("sortState"));
}
