#![allow(clippy::unwrap_used)]
#![allow(clippy::print_stdout)]

//! Timings of the sort and the filter against the targets of the plan, on a sheet of
//! 100,000 rows by 20 columns. They are `#[ignore]`d: run them in a release build with
//!
//! `cargo test --release -p ironcalc_base --lib perf_ -- --ignored --nocapture --test-threads 1`

use std::time::Instant;

use crate::expressions::types::Area;
use crate::test::util::new_empty_model;
use crate::types::Cell;
use crate::{SortKey, SortOptions, UserModel};

const ROWS: i32 = 100_000;
const COLUMNS: i32 = 20;

/// A deterministic pseudo random number
fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state >> 33
}

/// 100,000 rows of 20 columns. Column A is a number key, column B text of 1,000
/// distinct values, the rest numbers. With `text_key` the rows are not rows of numbers
/// only, as when a text column is there; without it, the rows are numbers from A to T.
fn sheet(with_text: bool, formulas: i32) -> UserModel<'static> {
    let mut model = new_empty_model();
    let mut state = 12345u64;
    let mut strings = Vec::new();
    for i in 0..1000 {
        strings.push(format!("Kunde {:04}", (i * 7919) % 1000));
    }
    let mut ids = Vec::new();
    if with_text {
        for text in &strings {
            ids.push(model.workbook.shared_strings.len() as i32);
            model.workbook.shared_strings.push(text.clone());
        }
    }
    for r in 1..=ROWS {
        let mut cells: Vec<(i32, Cell)> = Vec::new();
        for c in 1..=COLUMNS {
            let cell = if c == 2 && with_text {
                Cell::SharedString {
                    si: ids[(next(&mut state) % 1000) as usize],
                    s: 0,
                }
            } else {
                Cell::NumberCell {
                    v: (next(&mut state) % 1_000_000) as f64,
                    s: 0,
                }
            };
            cells.push((c, cell));
        }
        model.workbook.worksheets[0].sheet_data.set_row(r, cells);
    }
    let mut user = UserModel::from_model(model);
    user.pause_evaluation();
    for r in 1..=formulas {
        // formulas that read their own row, at the end of the row
        user.set_user_input(
            0,
            r * (ROWS / formulas.max(1)).max(1),
            21,
            &format!("=A{0}+C{0}", r * (ROWS / formulas.max(1)).max(1)),
        )
        .unwrap();
    }
    user.resume_evaluation();
    user.evaluate();
    user.flush_send_queue();
    user
}

fn range() -> Area {
    Area {
        sheet: 0,
        row: 1,
        column: 1,
        width: COLUMNS,
        height: ROWS,
    }
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn time_sort(label: &str, mut model: UserModel<'static>, key: i32, width_range: Area) {
    let keys = [SortKey {
        column: key,
        descending: false,
    }];
    let options = SortOptions::default();
    let start = Instant::now();
    model.sort_range(0, &width_range, &keys, &options).unwrap();
    let sort = ms(start);
    let bytes = model.flush_send_queue().len();
    let start = Instant::now();
    model.undo().unwrap();
    let undo = ms(start);
    let start = Instant::now();
    model.redo().unwrap();
    let redo = ms(start);
    println!(
        "PERF sort {label}: sort {sort:.0} ms, undo {undo:.0} ms, redo {redo:.0} ms, step {bytes} bytes (history holds it once)"
    );
}

#[test]
#[ignore]
fn perf_sort_numbers() {
    let mut a = range();
    a.width = COLUMNS;
    time_sort("100k x 20 numbers, number key", sheet(false, 0), 1, a);
}

#[test]
#[ignore]
fn perf_sort_text_key() {
    time_sort(
        "100k x 20 with a text column, text key",
        sheet(true, 0),
        2,
        range(),
    );
}

#[test]
#[ignore]
fn perf_sort_with_formulas() {
    // 10,000 formulas in column U, inside the range
    let mut a = range();
    a.width = 21;
    time_sort(
        "100k x 21, 10,000 formulas, number key",
        sheet(true, 10_000),
        1,
        a,
    );
}

#[test]
#[ignore]
fn perf_hide_rows() {
    let mut model = sheet(false, 0);
    let start = Instant::now();
    model.set_rows_hidden(0, 2, 100_001, true).unwrap();
    let hide = ms(start);
    let bytes = model.flush_send_queue().len();
    let start = Instant::now();
    model.set_rows_hidden(0, 2, 100_001, false).unwrap();
    let show = ms(start);
    println!("PERF hide 100,000 rows: {hide:.1} ms, {bytes} bytes; show {show:.1} ms");
}

#[test]
#[ignore]
fn perf_filter() {
    use crate::types::FilterCriteria;
    let mut model = sheet(true, 0);
    model.set_auto_filter(0, &range()).unwrap();
    model.flush_send_queue();
    let start = Instant::now();
    let list = model.filter_values(0, 2).unwrap();
    let list_ms = ms(start);
    assert_eq!(list.values.len(), 1000);
    let one = list.values[3].text.clone();
    let start = Instant::now();
    model
        .set_filter(
            0,
            2,
            FilterCriteria::Values {
                values: vec![one],
                blank: false,
                date_groups: vec![],
            },
        )
        .unwrap();
    let apply = ms(start);
    let bytes = model.flush_send_queue().len();
    let hidden = model.hidden_row_ranges(0, 1, 100_001).unwrap().len();
    // Half of the distinct values: many stretches of hidden rows
    let half: Vec<String> = list
        .values
        .iter()
        .step_by(2)
        .map(|v| v.text.clone())
        .collect();
    let start = Instant::now();
    model
        .set_filter(
            0,
            2,
            FilterCriteria::Values {
                values: half,
                blank: false,
                date_groups: vec![],
            },
        )
        .unwrap();
    let apply_half = ms(start);
    let bytes_half = model.flush_send_queue().len();
    let start = Instant::now();
    model.clear_filter(0, None).unwrap();
    let clear = ms(start);
    let start = Instant::now();
    model.undo().unwrap();
    let undo = ms(start);
    let start = Instant::now();
    model.redo().unwrap();
    let redo = ms(start);
    println!(
        "PERF filter 100k rows, 1,000 distinct: list {list_ms:.0} ms; apply (1 value) {apply:.0} ms, {bytes} bytes, {hidden} runs of hidden rows; apply (500 values) {apply_half:.0} ms, {bytes_half} bytes; clear {clear:.0} ms; undo {undo:.0} ms; redo {redo:.0} ms"
    );
}
