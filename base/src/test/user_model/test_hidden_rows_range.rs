#![allow(clippy::unwrap_used)]

//! Hiding and showing rows as ranges: one diff for the whole span.

use bitcode::decode;

use crate::test::user_model::util::{check_history, new_empty_user_model};
use crate::user_model::history::{Diff, QueueDiffs};
use crate::UserModel;

fn hidden(model: &UserModel, rows: &[i32]) -> Vec<bool> {
    rows.iter()
        .map(|r| model.model.is_row_hidden(0, *r).unwrap())
        .collect()
}

#[test]
fn hide_and_show_a_range_of_rows() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "x").unwrap();
    model.set_rows_hidden(0, 3, 6, true).unwrap();
    assert_eq!(
        hidden(&model, &[2, 3, 4, 5, 6, 7]),
        [false, true, true, true, true, false]
    );
    assert_eq!(model.hidden_row_ranges(0, 1, 20).unwrap(), vec![(3, 6)]);
    model.set_rows_hidden(0, 4, 5, false).unwrap();
    assert_eq!(
        model.hidden_row_ranges(0, 1, 20).unwrap(),
        vec![(3, 3), (6, 6)]
    );
}

#[test]
fn hiding_a_range_is_one_diff() {
    let mut model = new_empty_user_model();
    model.flush_send_queue();
    model.set_rows_hidden(0, 2, 100_001, true).unwrap();
    let bytes = model.flush_send_queue();
    assert!(bytes.len() < 1024, "{} bytes", bytes.len());
    let queue: Vec<QueueDiffs> = decode(&bytes).unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].list.len(), 1);
    assert!(matches!(queue[0].list[0], Diff::SetRowsHidden { .. }));
}

#[test]
fn undo_redo_and_external_diffs() {
    let rows = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    // Rows hidden by hand inside the span stay hidden after undoing a show
    let setup = |m: &mut UserModel| {
        m.set_user_input(0, 1, 1, "x").unwrap();
        m.set_rows_hidden(0, 5, 6, true).unwrap();
    };
    check_history(
        setup,
        |m| m.set_rows_hidden(0, 3, 8, true).unwrap(),
        |m| hidden(m, &rows),
    );
    check_history(
        setup,
        |m| m.set_rows_hidden(0, 4, 7, false).unwrap(),
        |m| hidden(m, &rows),
    );
}

#[test]
fn hide_then_undo_leaves_no_trace_in_the_rows() {
    let mut model = new_empty_user_model();
    let rows_before = model.model.workbook.worksheets[0].rows.clone();
    model.set_rows_hidden(0, 10, 500, true).unwrap();
    assert_eq!(model.model.workbook.worksheets[0].rows.len(), 491);
    model.undo().unwrap();
    assert_eq!(model.model.workbook.worksheets[0].rows, rows_before);
    model.redo().unwrap();
    assert_eq!(
        model.hidden_row_ranges(0, 1, 1000).unwrap(),
        vec![(10, 500)]
    );
}

#[test]
fn a_hidden_row_keeps_its_height_and_style() {
    let mut model = new_empty_user_model();
    model.set_rows_height(0, 5, 5, 40.0).unwrap();
    model.set_rows_hidden(0, 4, 6, true).unwrap();
    model.set_rows_hidden(0, 4, 6, false).unwrap();
    assert_eq!(model.get_row_height(0, 5).unwrap(), 40.0);
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(model.get_row_height(0, 5).unwrap(), 40.0);
}

#[test]
fn selection_moves_off_hidden_rows() {
    let mut model = new_empty_user_model();
    model.set_selected_cell(3, 1).unwrap();
    model.set_rows_hidden(0, 3, 4, true).unwrap();
    assert_eq!(model.get_selected_view().row, 5);
}

#[test]
fn invalid_rows_are_refused() {
    let mut model = new_empty_user_model();
    assert!(model.set_rows_hidden(0, 0, 3, true).is_err());
    assert!(model.set_rows_hidden(0, 5, 3, true).is_err());
    assert!(model.set_rows_hidden(0, 1, 2_000_000, true).is_err());
    assert!(model.set_rows_hidden(4, 1, 2, true).is_err());
}

#[test]
fn subtotal_follows_the_hidden_rows() {
    let mut model = new_empty_user_model();
    for r in 1..=5 {
        model.set_user_input(0, r, 1, &r.to_string()).unwrap();
    }
    model
        .set_user_input(0, 6, 1, "=SUBTOTAL(109,A1:A5)")
        .unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 6, 1).unwrap(), "15");
    model.set_rows_hidden(0, 2, 3, true).unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 6, 1).unwrap(), "10");
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 6, 1).unwrap(), "15");
}

// Grouped rows keep their outline level when a filter hides and shows them, and a row
// with nothing but a level keeps its entry when it is shown again
#[test]
fn hiding_rows_keeps_their_outline_level() {
    let mut model = new_empty_user_model();
    model.group_rows(0, 2, 5).unwrap();
    model.set_rows_hidden(0, 1, 10, true).unwrap();
    model.set_rows_hidden(0, 1, 10, false).unwrap();
    for row in 2..=5 {
        assert_eq!(model.get_row_outline_level(0, row).unwrap(), 1);
    }
    assert_eq!(model.get_row_outline_level(0, 6).unwrap(), 0);
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(model.get_row_outline_level(0, 3).unwrap(), 1);
    assert!(!model.model.is_row_hidden(0, 3).unwrap());
}
