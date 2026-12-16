#![allow(clippy::unwrap_used)]

//! Sorting a range of rows: the order of every kind of value, German collation, formulas,
//! hidden rows, refusals, and the history.

use bitcode::decode;

use crate::expressions::types::Area;
use crate::test::user_model::util::{check_history, new_empty_user_model};
use crate::types::Link;
use crate::user_model::history::{Diff, QueueDiffs};
use crate::{
    SortKey, SortOptions, UserModel, MAX_SORT_KEYS, SORT_ARRAY_ERROR, SORT_MERGED_CELLS_ERROR,
};

fn area(row: i32, column: i32, width: i32, height: i32) -> Area {
    Area {
        sheet: 0,
        row,
        column,
        width,
        height,
    }
}

fn asc(column: i32) -> SortKey {
    SortKey {
        column,
        descending: false,
    }
}

fn desc(column: i32) -> SortKey {
    SortKey {
        column,
        descending: true,
    }
}

const PLAIN: SortOptions = SortOptions {
    has_header: false,
    case_sensitive: false,
};

/// A model with `values` in column A, from row 1
fn column_of(values: &[&str]) -> UserModel<'static> {
    let mut model = new_empty_user_model();
    for (i, value) in values.iter().enumerate() {
        if !value.is_empty() {
            model.set_user_input(0, i as i32 + 1, 1, value).unwrap();
        }
    }
    model
}

fn read(model: &UserModel, column: i32, rows: i32) -> Vec<String> {
    (1..=rows)
        .map(|r| model.get_formatted_cell_value(0, r, column).unwrap())
        .collect()
}

fn sorted(values: &[&str], key: SortKey, options: SortOptions) -> Vec<String> {
    let mut model = column_of(values);
    model
        .sort_range(0, &area(1, 1, 1, values.len() as i32), &[key], &options)
        .unwrap();
    read(&model, 1, values.len() as i32)
}

#[test]
fn numbers_ascending_and_descending_with_blanks_last() {
    let values = ["3", "", "1", "10", "", "-2.5", "2"];
    assert_eq!(
        sorted(&values, asc(1), PLAIN),
        ["-2.5", "1", "2", "3", "10", "", ""]
    );
    // Empty cells stay last when the order is reversed
    assert_eq!(
        sorted(&values, desc(1), PLAIN),
        ["10", "3", "2", "1", "-2.5", "", ""]
    );
}

#[test]
fn every_kind_of_value_has_its_place() {
    // number, text, FALSE, TRUE, error, blank
    let values = [
        "=1/0", "TRUE", "b", "", "7", "FALSE", "a", "-1", "=NA()", "TRUE", "FALSE",
    ];
    let up = sorted(&values, asc(1), PLAIN);
    assert_eq!(
        up,
        ["-1", "7", "a", "b", "FALSE", "FALSE", "TRUE", "TRUE", "#DIV/0!", "#N/A", ""]
    );
    let down = sorted(&values, desc(1), PLAIN);
    assert_eq!(
        down,
        ["#DIV/0!", "#N/A", "TRUE", "TRUE", "FALSE", "FALSE", "b", "a", "7", "-1", ""]
    );
}

#[test]
fn dates_are_numbers() {
    let values = ["2026-03-01", "2025-12-24", "2026-01-15"];
    let mut model = column_of(&values);
    model
        .sort_range(0, &area(1, 1, 1, 3), &[asc(1)], &PLAIN)
        .unwrap();
    assert_eq!(
        read(&model, 1, 3),
        ["2025-12-24", "2026-01-15", "2026-03-01"]
    );
}

#[test]
fn german_collation() {
    let values = [
        "Zebra", "Äpfel", "apfel", "Apfel", "Straße", "Strasse", "Ärmel", "Zahn", "ärger",
    ];
    // a-umlaut sorts with a, sharp s with ss, and case does not matter
    let expected = [
        "apfel", "Apfel", "Äpfel", "ärger", "Ärmel", "Strasse", "Straße", "Zahn", "Zebra",
    ];
    assert_eq!(sorted(&values, asc(1), PLAIN), expected);
    let mut reversed = expected.to_vec();
    reversed.reverse();
    // Ties keep their order when descending too, so apfel stays before Apfel
    let down = sorted(&values, desc(1), PLAIN);
    assert_eq!(
        down,
        ["Zebra", "Zahn", "Straße", "Strasse", "Ärmel", "ärger", "Äpfel", "apfel", "Apfel"]
    );
    // o-umlaut and u-umlaut too, and z comes after them all
    assert_eq!(
        sorted(&["z", "ü", "u", "ö", "o", "v"], asc(1), PLAIN),
        ["o", "ö", "u", "ü", "v", "z"]
    );
}

#[test]
fn case_and_ties() {
    let case = SortOptions {
        has_header: false,
        case_sensitive: true,
    };
    let values = ["B", "a", "A", "b"];
    // Without case sensitivity "a" and "A" are equal, so they keep their order
    assert_eq!(sorted(&values, asc(1), PLAIN), ["a", "A", "B", "b"]);
    // With it, lower case comes before upper case
    assert_eq!(sorted(&values, asc(1), case), ["a", "A", "b", "B"]);
    assert_eq!(sorted(&values, desc(1), case), ["B", "b", "A", "a"]);
    // Digits come before letters, and shorter before longer
    assert_eq!(
        sorted(&["ab", "a", "x9", "a b", "x1", "9"], asc(1), PLAIN),
        ["9", "a", "a b", "ab", "x1", "x9"]
    );
}

#[test]
fn ties_keep_their_order_and_levels_break_them() {
    let mut model = new_empty_user_model();
    let rows = [
        ("b", "2", "x"),
        ("a", "2", "y"),
        ("b", "1", "z"),
        ("a", "2", "w"),
        ("a", "1", "v"),
    ];
    for (i, (a, b, c)) in rows.iter().enumerate() {
        let r = i as i32 + 1;
        model.set_user_input(0, r, 1, a).unwrap();
        model.set_user_input(0, r, 2, b).unwrap();
        model.set_user_input(0, r, 3, c).unwrap();
    }
    // One level: ties keep their order
    model
        .sort_range(0, &area(1, 1, 3, 5), &[asc(1)], &PLAIN)
        .unwrap();
    assert_eq!(read(&model, 3, 5), ["y", "w", "v", "x", "z"]);
    // Two levels: column B descending inside each A
    model
        .sort_range(0, &area(1, 1, 3, 5), &[asc(1), desc(2)], &PLAIN)
        .unwrap();
    assert_eq!(read(&model, 3, 5), ["y", "w", "v", "x", "z"]);
    model
        .sort_range(0, &area(1, 1, 3, 5), &[asc(2), asc(1)], &PLAIN)
        .unwrap();
    assert_eq!(read(&model, 3, 5), ["v", "z", "y", "w", "x"]);
}

#[test]
fn up_to_64_levels() {
    let mut model = new_empty_user_model();
    for r in 1..=4 {
        model.set_user_input(0, r, 1, &(4 - r).to_string()).unwrap();
    }
    let keys: Vec<SortKey> = (0..MAX_SORT_KEYS).map(|_| asc(1)).collect();
    model
        .sort_range(0, &area(1, 1, 1, 4), &keys, &PLAIN)
        .unwrap();
    assert_eq!(read(&model, 1, 4), ["0", "1", "2", "3"]);
    let keys: Vec<SortKey> = (0..=MAX_SORT_KEYS).map(|_| asc(1)).collect();
    assert!(model
        .sort_range(0, &area(1, 1, 1, 4), &keys, &PLAIN)
        .is_err());
    assert!(model.sort_range(0, &area(1, 1, 1, 4), &[], &PLAIN).is_err());
}

#[test]
fn a_header_stays() {
    let mut model = column_of(&["Name", "c", "a", "b"]);
    let header = SortOptions {
        has_header: true,
        case_sensitive: false,
    };
    model
        .sort_range(0, &area(1, 1, 1, 4), &[asc(1)], &header)
        .unwrap();
    assert_eq!(read(&model, 1, 4), ["Name", "a", "b", "c"]);
}

#[test]
fn only_the_columns_of_the_range_move() {
    let mut model = new_empty_user_model();
    for (r, (a, b, c)) in [("3", "x", "p"), ("1", "y", "q"), ("2", "z", "r")]
        .iter()
        .enumerate()
    {
        let r = r as i32 + 1;
        model.set_user_input(0, r, 1, a).unwrap();
        model.set_user_input(0, r, 2, b).unwrap();
        model.set_user_input(0, r, 3, c).unwrap();
    }
    // A and B sort, C is left alone
    model
        .sort_range(0, &area(1, 1, 2, 3), &[asc(1)], &PLAIN)
        .unwrap();
    assert_eq!(read(&model, 1, 3), ["1", "2", "3"]);
    assert_eq!(read(&model, 2, 3), ["y", "z", "x"]);
    assert_eq!(read(&model, 3, 3), ["p", "q", "r"]);
    // The key must be in the range
    assert!(model
        .sort_range(0, &area(1, 1, 2, 3), &[asc(3)], &PLAIN)
        .is_err());
    assert!(model
        .sort_range(0, &area(0, 1, 2, 3), &[asc(1)], &PLAIN)
        .is_err());
}

#[test]
fn styles_move_with_the_cells() {
    let mut model = column_of(&["2", "1"]);
    model
        .update_range_style(&area(1, 1, 1, 1), "font.b", "true")
        .unwrap();
    model
        .sort_range(0, &area(1, 1, 1, 2), &[asc(1)], &PLAIN)
        .unwrap();
    assert!(!model.get_cell_style(0, 1, 1).unwrap().font.b);
    assert!(model.get_cell_style(0, 2, 1).unwrap().font.b);
}

#[test]
fn hidden_rows_stay_where_they_are() {
    let mut model = column_of(&["5", "4", "3", "2", "1"]);
    model.set_rows_hidden(0, 2, 2, true).unwrap();
    model.set_rows_hidden(0, 4, 4, true).unwrap();
    model
        .sort_range(0, &area(1, 1, 1, 5), &[asc(1)], &PLAIN)
        .unwrap();
    // Rows 2 and 4 keep 4 and 2; 5, 3 and 1 are sorted among rows 1, 3 and 5
    assert_eq!(read(&model, 1, 5), ["1", "4", "3", "2", "5"]);
    assert_eq!(model.hidden_row_ranges(0, 1, 10).unwrap(), [(2, 2), (4, 4)]);
}

#[test]
fn formulas_move_as_copies() {
    let mut model = new_empty_user_model();
    // A: key; B, C: factors; D: =B*C reads its own row; E reads the row above
    let data = [("3", "2", "10"), ("1", "3", "10"), ("2", "4", "10")];
    for (i, (a, b, c)) in data.iter().enumerate() {
        let r = i as i32 + 1;
        model.set_user_input(0, r, 1, a).unwrap();
        model.set_user_input(0, r, 2, b).unwrap();
        model.set_user_input(0, r, 3, c).unwrap();
        model
            .set_user_input(0, r, 4, &format!("=B{r}*C{r}"))
            .unwrap();
        model
            .set_user_input(0, r, 5, &format!("=$A$1+A{r}"))
            .unwrap();
    }
    model.set_user_input(0, 5, 1, "=SUM(D1:D3)").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 5, 1).unwrap(), "90");
    let before: Vec<String> = (1..=3)
        .map(|r| model.get_cell_content(0, r, 4).unwrap())
        .collect();
    assert_eq!(before, ["=B1*C1", "=B2*C2", "=B3*C3"]);

    model
        .sort_range(0, &area(1, 1, 5, 3), &[asc(1)], &PLAIN)
        .unwrap();
    // Each row still reads its own row
    assert_eq!(read(&model, 1, 3), ["1", "2", "3"]);
    assert_eq!(read(&model, 4, 3), ["30", "40", "20"]);
    for r in 1..=3 {
        assert_eq!(
            model.get_cell_content(0, r, 4).unwrap(),
            format!("=B{r}*C{r}")
        );
        // An absolute reference is the same where it went
        assert_eq!(
            model.get_cell_content(0, r, 5).unwrap(),
            format!("=$A$1+A{r}")
        );
    }
    // What is outside the range reads the same cells, and the sum is the same
    assert_eq!(model.get_formatted_cell_value(0, 5, 1).unwrap(), "90");

    // Undo puts the formulas back as they were, text and values
    model.undo().unwrap();
    let after_undo: Vec<String> = (1..=3)
        .map(|r| model.get_cell_content(0, r, 4).unwrap())
        .collect();
    assert_eq!(after_undo, before);
    assert_eq!(read(&model, 4, 3), ["20", "30", "40"]);
    assert_eq!(model.get_formatted_cell_value(0, 5, 1).unwrap(), "90");
    model.redo().unwrap();
    assert_eq!(read(&model, 4, 3), ["30", "40", "20"]);
}

#[test]
fn a_reference_to_another_row_of_the_range_reads_another_cell() {
    let mut model = new_empty_user_model();
    for (r, v) in ["10", "30", "20"].iter().enumerate() {
        model.set_user_input(0, r as i32 + 1, 1, v).unwrap();
    }
    // B2 reads the cell above it
    model.set_user_input(0, 1, 2, "x").unwrap();
    model.set_user_input(0, 2, 2, "=A1").unwrap();
    model.set_user_input(0, 3, 2, "y").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 2, 2).unwrap(), "10");
    model
        .sort_range(0, &area(1, 1, 2, 3), &[asc(1)], &PLAIN)
        .unwrap();
    // 30 and its formula went from row 2 to row 3, where "the cell above" holds 20
    assert_eq!(read(&model, 1, 3), ["10", "20", "30"]);
    assert_eq!(model.get_cell_content(0, 3, 2).unwrap(), "=A2");
    assert_eq!(model.get_formatted_cell_value(0, 3, 2).unwrap(), "20");
}

#[test]
fn merged_cells_of_unequal_size_are_refused() {
    let mut model = column_of(&["3", "2", "1", "4"]);
    model.merge_cells(&area(1, 2, 2, 1)).unwrap();
    // One row has a merged cell and the others do not
    let before = read(&model, 1, 4);
    let err = model
        .sort_range(0, &area(1, 1, 3, 4), &[asc(1)], &PLAIN)
        .unwrap_err();
    assert_eq!(err, SORT_MERGED_CELLS_ERROR);
    assert_eq!(read(&model, 1, 4), before);

    // A merged cell more than one row tall
    let mut model = column_of(&["3", "2", "1", "4"]);
    model.merge_cells(&area(1, 2, 1, 2)).unwrap();
    assert_eq!(
        model
            .sort_range(0, &area(1, 1, 2, 4), &[asc(1)], &PLAIN)
            .unwrap_err(),
        SORT_MERGED_CELLS_ERROR
    );
    // A merged cell that goes out of the range
    let mut model = column_of(&["3", "2", "1", "4"]);
    model.merge_cells(&area(2, 1, 2, 1)).unwrap();
    assert_eq!(
        model
            .sort_range(0, &area(1, 1, 1, 4), &[asc(1)], &PLAIN)
            .unwrap_err(),
        SORT_MERGED_CELLS_ERROR
    );
}

#[test]
fn merged_cells_of_the_same_size_in_every_row_sort() {
    let mut model = new_empty_user_model();
    for (r, (a, b)) in [("3", "c"), ("1", "a"), ("2", "b")].iter().enumerate() {
        let r = r as i32 + 1;
        model.set_user_input(0, r, 1, a).unwrap();
        model.set_user_input(0, r, 2, b).unwrap();
        model.merge_cells(&area(r, 2, 2, 1)).unwrap();
    }
    let merged = model.model.workbook.worksheets[0].merged_cells.clone();
    model
        .sort_range(0, &area(1, 1, 3, 3), &[asc(1)], &PLAIN)
        .unwrap();
    assert_eq!(read(&model, 2, 3), ["a", "b", "c"]);
    assert_eq!(model.model.workbook.worksheets[0].merged_cells, merged);
    // A header row may have merged cells of its own
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "Title").unwrap();
    model.merge_cells(&area(1, 1, 3, 1)).unwrap();
    for (r, v) in ["2", "1"].iter().enumerate() {
        model.set_user_input(0, r as i32 + 2, 1, v).unwrap();
    }
    let header = SortOptions {
        has_header: true,
        case_sensitive: false,
    };
    model
        .sort_range(0, &area(1, 1, 3, 3), &[asc(1)], &header)
        .unwrap();
    assert_eq!(read(&model, 1, 3), ["Title", "1", "2"]);
}

#[test]
fn part_of_an_array_formula_is_refused() {
    let mut model = column_of(&["3", "1", "2", ""]);
    model
        .set_user_array_formula(0, 1, 3, 1, 3, "=A1:A3*2")
        .unwrap();
    assert_eq!(
        model
            .sort_range(0, &area(1, 1, 3, 3), &[asc(1)], &PLAIN)
            .unwrap_err(),
        SORT_ARRAY_ERROR
    );
    // A range that does not touch it is fine
    model
        .sort_range(0, &area(1, 1, 2, 3), &[asc(1)], &PLAIN)
        .unwrap();
    // A dynamic array that spills into the range
    let mut model = column_of(&["3", "1", "2"]);
    model.set_user_input(0, 1, 2, "=SEQUENCE(3)").unwrap();
    assert_eq!(
        model
            .sort_range(0, &area(1, 1, 2, 3), &[asc(1)], &PLAIN)
            .unwrap_err(),
        SORT_ARRAY_ERROR
    );
}

#[test]
fn a_sort_that_changes_nothing_is_not_a_step() {
    let mut model = column_of(&["1", "2", "3"]);
    model.flush_send_queue();
    model
        .sort_range(0, &area(1, 1, 1, 3), &[asc(1)], &PLAIN)
        .unwrap();
    assert!(model.flush_send_queue().len() < 8);
    model.undo().unwrap(); // undoes the last input, not a sort
    assert_eq!(model.get_formatted_cell_value(0, 3, 1).unwrap(), "");
}

#[test]
fn links_move_with_their_cells() {
    let mut model = column_of(&["b", "a"]);
    let link = Link::External {
        target: "https://example.com".to_string(),
        tooltip: None,
    };
    model.set_cell_link(0, 1, 1, link.clone(), None).unwrap();
    model
        .sort_range(0, &area(1, 1, 1, 2), &[asc(1)], &PLAIN)
        .unwrap();
    assert_eq!(model.get_cell_link(0, 2, 1).unwrap(), Some(link));
    assert_eq!(model.get_cell_link(0, 1, 1).unwrap(), None);
    model.undo().unwrap();
    assert!(model.get_cell_link(0, 1, 1).unwrap().is_some());
    assert!(model.get_cell_link(0, 2, 1).unwrap().is_none());
}

fn grid(model: &UserModel) -> Vec<String> {
    let mut out = Vec::new();
    for r in 1..=8 {
        for c in 1..=4 {
            out.push(format!(
                "{}|{}",
                model.get_cell_content(0, r, c).unwrap(),
                model.get_formatted_cell_value(0, r, c).unwrap()
            ));
        }
    }
    out
}

fn ledger(model: &mut UserModel) {
    let data = [
        ("d", "4"),
        ("b", "2"),
        ("é", "5"),
        ("a", "1"),
        ("c", "3"),
        ("", "9"),
    ];
    for (i, (a, b)) in data.iter().enumerate() {
        let r = i as i32 + 1;
        if !a.is_empty() {
            model.set_user_input(0, r, 1, a).unwrap();
        }
        model.set_user_input(0, r, 2, b).unwrap();
        model.set_user_input(0, r, 3, &format!("=B{r}*2")).unwrap();
    }
    model.set_user_input(0, 8, 3, "=SUM(C1:C6)").unwrap();
}

#[test]
fn undo_redo_and_external_diffs() {
    check_history(
        ledger,
        |m| {
            m.sort_range(0, &area(1, 1, 3, 6), &[asc(1)], &PLAIN)
                .unwrap()
        },
        grid,
    );
    check_history(
        ledger,
        |m| {
            m.sort_range(0, &area(1, 1, 3, 6), &[desc(2)], &PLAIN)
                .unwrap()
        },
        grid,
    );
    // With a row hidden
    check_history(
        |m| {
            ledger(m);
            m.set_rows_hidden(0, 2, 3, true).unwrap();
        },
        |m| {
            m.sort_range(0, &area(1, 1, 3, 6), &[asc(2)], &PLAIN)
                .unwrap()
        },
        grid,
    );
}

#[test]
fn a_sort_is_one_history_step() {
    let mut model = column_of(&["3", "1", "2"]);
    let before = model.flush_send_queue();
    assert!(!before.is_empty());
    model
        .sort_range(0, &area(1, 1, 1, 3), &[asc(1)], &PLAIN)
        .unwrap();
    let step = model.flush_send_queue();
    let queue: Vec<QueueDiffs> = decode(&step).unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].list.len(), 1);
    assert!(matches!(queue[0].list[0], Diff::SortRows { .. }));
    model.undo().unwrap();
    assert_eq!(read(&model, 1, 3), ["3", "1", "2"]);
    model.undo().unwrap();
    // Undoing the sort took one undo: the next one is the last input
    assert_eq!(read(&model, 1, 3), ["3", "1", ""]);
}

#[test]
fn a_group_holds_a_sort_with_other_steps() {
    let mut model = column_of(&["3", "1", "2"]);
    model.begin_group();
    model
        .sort_range(0, &area(1, 1, 1, 3), &[asc(1)], &PLAIN)
        .unwrap();
    model.set_user_input(0, 4, 1, "0").unwrap();
    model.end_group().unwrap();
    model.undo().unwrap();
    assert_eq!(read(&model, 1, 4), ["3", "1", "2", ""]);
}

#[test]
fn a_step_costs_about_four_bytes_a_row() {
    let n = 2000;
    let mut model = new_empty_user_model();
    for r in 1..=n {
        // The keys go down, so every row moves
        model.set_user_input(0, r, 1, &(n - r).to_string()).unwrap();
        model.set_user_input(0, r, 2, "text").unwrap();
        model.set_user_input(0, r, 3, &format!("=A{r}+1")).unwrap();
    }
    model.flush_send_queue();
    model
        .sort_range(0, &area(1, 1, 3, n), &[asc(1)], &PLAIN)
        .unwrap();
    let bytes = model.flush_send_queue().len();
    assert!(bytes < 5 * n as usize + 64, "{bytes} bytes for {n} rows");
}

#[test]
fn what_is_evaluated_after_the_sort_is_right() {
    let mut model = column_of(&["3", "1", "2"]);
    model.set_user_input(0, 1, 2, "=A1*10").unwrap();
    model.set_user_input(0, 2, 2, "=A2*10").unwrap();
    model.set_user_input(0, 3, 2, "=A3*10").unwrap();
    model.set_user_input(0, 5, 1, "=SUM(B1:B3)").unwrap();
    model.set_user_input(0, 5, 2, "=B1").unwrap();
    model
        .sort_range(0, &area(1, 1, 2, 3), &[asc(1)], &PLAIN)
        .unwrap();
    assert_eq!(read(&model, 2, 3), ["10", "20", "30"]);
    assert_eq!(model.get_formatted_cell_value(0, 5, 1).unwrap(), "60");
    assert_eq!(model.get_formatted_cell_value(0, 5, 2).unwrap(), "10");
}
