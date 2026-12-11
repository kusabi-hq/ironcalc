#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

//! Incremental evaluation (`Model::evaluate_changes`) against a full one
//! (`Model::evaluate`) on every calc fixture: after a few edits of each kind,
//! both must give the same value in every cell.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ironcalc::import::load_from_xlsx;
use ironcalc_base::expressions::types::Area;
use ironcalc_base::types::{ArrayKind, Cell};
use ironcalc_base::Model;

type Values = BTreeMap<(u32, i32, i32), String>;

fn fixtures(dir: &Path, found: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            fixtures(&path, found);
        } else if path.extension().is_some_and(|e| e == "xlsx") {
            found.push(path);
        }
    }
}

fn values(model: &Model) -> Values {
    let mut values = BTreeMap::new();
    for (sheet, worksheet) in model.workbook.worksheets.iter().enumerate() {
        for (row, column, _) in worksheet.sheet_data.cells() {
            let value = model
                .get_formatted_cell_value(sheet as u32, row, column)
                .unwrap();
            values.insert((sheet as u32, row, column), value);
        }
    }
    values
}

fn copy<'a>(model: &Model) -> Model<'a> {
    Model::from_bytes(&model.to_bytes(), "en").unwrap()
}

enum Edit {
    Input(u32, i32, i32, String),
    Clear(u32, i32, i32),
}

/// A few edits of each kind: a number changed, a formula replaced by a
/// number, a cell cleared and a new formula typed next to the data
fn edits(model: &Model) -> Vec<Edit> {
    let mut numbers = Vec::new();
    let mut formulas = Vec::new();
    let mut others = Vec::new();
    let mut arrays = Vec::new();
    let mut last = BTreeMap::new();
    for (sheet, worksheet) in model.workbook.worksheets.iter().enumerate() {
        let sheet = sheet as u32;
        for (row, column, cell) in worksheet.sheet_data.cells() {
            let entry = last.entry(sheet).or_insert((row, column));
            *entry = (entry.0.max(row), entry.1.max(column));
            match &*cell {
                Cell::NumberCell { .. } => numbers.push((sheet, row, column)),
                Cell::CellFormula { .. } => formulas.push((sheet, row, column)),
                Cell::ArrayFormula {
                    kind: ArrayKind::Dynamic,
                    r: (width, height),
                    ..
                } if width * height > 1 => {
                    let (r, c) = if *height > 1 {
                        (row + 1, column)
                    } else {
                        (row, column + 1)
                    };
                    arrays.push((sheet, r, c));
                }
                Cell::SpillCell { .. } | Cell::ArrayFormula { .. } => {}
                _ => others.push((sheet, row, column)),
            }
        }
    }
    let pick = |cells: &[(u32, i32, i32)], count: usize| -> Vec<(u32, i32, i32)> {
        if cells.is_empty() {
            return vec![];
        }
        (0..count)
            .map(|i| cells[(i * 7919 + cells.len() / 2) % cells.len()])
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    };
    let mut edits = Vec::new();
    for (sheet, row, column) in pick(&numbers, 3) {
        let value = model
            .get_localized_cell_content(sheet, row, column)
            .unwrap();
        let number: f64 = value.parse().unwrap_or(0.0);
        edits.push(Edit::Input(sheet, row, column, format!("{}", number + 1.0)));
    }
    for (sheet, row, column) in pick(&formulas, 3) {
        edits.push(Edit::Input(sheet, row, column, "7".to_string()));
    }
    for (sheet, row, column) in pick(&numbers, 2).into_iter().chain(pick(&others, 1)) {
        edits.push(Edit::Clear(sheet, row, column));
    }
    // Block a dynamic array, then unblock it
    for (sheet, row, column) in pick(&arrays, 2) {
        edits.push(Edit::Input(sheet, row, column, "blocker".to_string()));
        edits.push(Edit::Clear(sheet, row, column));
    }
    for (sheet, (row, column)) in last {
        if let Some(&(_, r, c)) = numbers.iter().find(|(s, _, _)| *s == sheet) {
            let formula = format!(
                "=SUM({}{}:{}{})*2",
                column_name(c),
                r,
                column_name(column),
                row
            );
            if row < 1_048_576 && column < 16_384 {
                edits.push(Edit::Input(sheet, row + 1, column + 1, formula));
            }
        }
    }
    edits
}

fn column_name(column: i32) -> String {
    let mut name = String::new();
    let mut column = column;
    while column > 0 {
        let rest = (column - 1) % 26;
        name.insert(0, (b'A' + rest as u8) as char);
        column = (column - 1) / 26;
    }
    name
}

fn apply(model: &mut Model, edit: &Edit) -> Area {
    match edit {
        Edit::Input(sheet, row, column, value) => {
            model
                .set_user_input(*sheet, *row, *column, value.clone())
                .unwrap();
            Area {
                sheet: *sheet,
                row: *row,
                column: *column,
                width: 1,
                height: 1,
            }
        }
        Edit::Clear(sheet, row, column) => {
            let area = Area {
                sheet: *sheet,
                row: *row,
                column: *column,
                width: 1,
                height: 1,
            };
            model.range_clear_contents(&area).unwrap();
            area
        }
    }
}

#[test]
fn incremental_evaluation_matches_full_evaluation() {
    let mut paths = vec![
        PathBuf::from("tests/DynamicArrays.xlsx"),
        PathBuf::from("tests/dynamic_arrays.xlsx"),
        PathBuf::from("tests/example.xlsx"),
    ];
    fixtures(Path::new("tests/calc_tests"), &mut paths);
    assert!(paths.len() > 100);
    let mut incremental_count = 0;
    let mut edit_count = 0;
    for path in paths {
        let name = path.display().to_string();
        let Ok(mut loaded) = load_from_xlsx(&name, "en", "UTC", "en") else {
            continue;
        };
        loaded.evaluate();
        let edits = edits(&loaded);
        let mut incremental = copy(&loaded);
        // The first call evaluates everything and builds the graph
        assert!(!incremental.evaluate_changes(&[]));
        let mut full = copy(&loaded);
        full.evaluate();
        for edit in &edits {
            let area = apply(&mut incremental, edit);
            apply(&mut full, edit);
            if incremental.evaluate_changes(&[area]) {
                incremental_count += 1;
            }
            edit_count += 1;
            full.evaluate();
            // Volatile cells (RAND, …) differ between full evaluations. A
            // random integer can repeat, so the oracle runs several times.
            let expected = values(&full);
            let mut unstable = BTreeSet::new();
            let mut again = copy(&full);
            // Without volatile cells one run is enough
            for run in 0..4 {
                if run > 0 && unstable.is_empty() {
                    break;
                }
                again.evaluate();
                for (key, value) in values(&again) {
                    if expected.get(&key) != Some(&value) {
                        unstable.insert(key);
                    }
                }
            }
            let actual = values(&incremental);
            let keys: BTreeSet<_> = expected.keys().chain(actual.keys()).collect();
            for key in keys {
                if unstable.contains(key) {
                    continue;
                }
                assert_eq!(
                    actual.get(key),
                    expected.get(key),
                    "{name}: cell {key:?} differs after editing {:?}",
                    match edit {
                        Edit::Input(s, r, c, v) => format!("({s},{r},{c}) := {v}"),
                        Edit::Clear(s, r, c) => format!("clear ({s},{r},{c})"),
                    }
                );
            }
        }
    }
    // Most edits must have taken the incremental path, or this tests nothing
    assert!(
        incremental_count * 2 > edit_count,
        "{incremental_count} of {edit_count} edits were incremental"
    );
    println!("{incremental_count} of {edit_count} edits were incremental");
}
