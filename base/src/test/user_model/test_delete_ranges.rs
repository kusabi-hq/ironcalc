#![allow(clippy::unwrap_used)]

//! Deleting and inserting rows and columns: ranges shrink instead of becoming
//! `#REF!`, and undo, redo and the external diffs bring the formulas back.

use crate::test::user_model::util::new_empty_user_model;
use crate::UserModel;

#[derive(Clone, Copy)]
enum Op {
    DeleteRows(i32, i32),
    DeleteColumns(i32, i32),
    InsertRows(i32, i32),
    InsertColumns(i32, i32),
}

impl Op {
    fn apply(self, model: &mut UserModel, sheet: u32) {
        match self {
            Op::DeleteRows(row, count) => model.delete_rows(sheet, row, count).unwrap(),
            Op::DeleteColumns(column, count) => model.delete_columns(sheet, column, count).unwrap(),
            Op::InsertRows(row, count) => model.insert_rows(sheet, row, count).unwrap(),
            Op::InsertColumns(column, count) => model.insert_columns(sheet, column, count).unwrap(),
        }
    }
}

// The formula cell is far from the ranges used in the tests: J20.
const ROW: i32 = 20;
const COLUMN: i32 = 10;

/// Where the formula cell is on its sheet after `op` (only if on the same sheet)
fn moved(op: Op) -> (i32, i32) {
    match op {
        Op::DeleteRows(_, n) => (ROW - n, COLUMN),
        Op::DeleteColumns(_, n) => (ROW, COLUMN - n),
        Op::InsertRows(_, n) => (ROW + n, COLUMN),
        Op::InsertColumns(_, n) => (ROW, COLUMN + n),
    }
}

fn two_sheets<'a>() -> UserModel<'a> {
    let mut model = new_empty_user_model();
    model.new_sheet().unwrap();
    model
}

/// Puts `formula` in J20 of `formula_sheet`, applies `op` on the first sheet and
/// checks the formula, then undo, redo, and the same through the external diffs
/// replayed in another model. Returns the formula after the operation.
fn check_on_sheet(formula_sheet: u32, formula: &str, op: Op, expected: &str) {
    let (new_row, new_column) = if formula_sheet == 0 {
        moved(op)
    } else {
        (ROW, COLUMN)
    };
    let mut model = two_sheets();
    model
        .set_user_input(formula_sheet, ROW, COLUMN, formula)
        .unwrap();
    let setup = model.flush_send_queue();
    let mut remote = new_empty_user_model();
    remote.apply_external_diffs(&setup).unwrap();

    op.apply(&mut model, 0);
    let step = model.flush_send_queue();
    let content = |m: &UserModel, row, column| m.get_cell_content(formula_sheet, row, column);
    assert_eq!(content(&model, new_row, new_column).unwrap(), expected);

    // Undo puts the formula back exactly
    model.undo().unwrap();
    assert_eq!(content(&model, ROW, COLUMN).unwrap(), formula);
    let undo = model.flush_send_queue();
    // Redo applies the change again
    model.redo().unwrap();
    assert_eq!(content(&model, new_row, new_column).unwrap(), expected);
    let redo = model.flush_send_queue();
    // and so does a second round
    model.undo().unwrap();
    assert_eq!(content(&model, ROW, COLUMN).unwrap(), formula);
    model.redo().unwrap();
    assert_eq!(content(&model, new_row, new_column).unwrap(), expected);

    // Another model that replays what was queued
    remote.apply_external_diffs(&step).unwrap();
    assert_eq!(content(&remote, new_row, new_column).unwrap(), expected);
    remote.apply_external_diffs(&undo).unwrap();
    assert_eq!(content(&remote, ROW, COLUMN).unwrap(), formula);
    remote.apply_external_diffs(&redo).unwrap();
    assert_eq!(content(&remote, new_row, new_column).unwrap(), expected);

    // Reverting the diffs of the change in that model
    remote.undo_external_diffs(&redo).unwrap();
    assert_eq!(content(&remote, ROW, COLUMN).unwrap(), formula);
    remote.apply_external_diffs(&redo).unwrap();
    assert_eq!(content(&remote, new_row, new_column).unwrap(), expected);
    remote.undo_external_diffs(&step).unwrap();
    assert_eq!(content(&remote, ROW, COLUMN).unwrap(), formula);
}

fn check(formula: &str, op: Op, expected: &str) {
    check_on_sheet(0, formula, op, expected);
}

#[test]
fn delete_first_or_last_row_shrinks_the_range() {
    check("=SUM(A1:A5)", Op::DeleteRows(1, 1), "=SUM(A1:A4)");
    check("=SUM(A1:A5)", Op::DeleteRows(5, 1), "=SUM(A1:A4)");
}

#[test]
fn delete_first_or_last_column_shrinks_the_range() {
    check("=SUM(B2:D2)", Op::DeleteColumns(2, 1), "=SUM(B2:C2)");
    check("=SUM(B2:D2)", Op::DeleteColumns(4, 1), "=SUM(B2:C2)");
}

#[test]
fn delete_inside_the_range_shrinks_it() {
    check("=SUM(A1:A5)", Op::DeleteRows(3, 1), "=SUM(A1:A4)");
    check("=SUM(A1:A5)", Op::DeleteRows(2, 3), "=SUM(A1:A2)");
    check("=SUM(B2:F2)", Op::DeleteColumns(3, 2), "=SUM(B2:D2)");
}

#[test]
fn delete_several_rows_overlapping_the_start() {
    check("=SUM(A3:A10)", Op::DeleteRows(1, 4), "=SUM(A1:A6)");
    check("=SUM(A3:A10)", Op::DeleteRows(2, 2), "=SUM(A2:A8)");
    check("=SUM(A1:A10)", Op::DeleteRows(1, 3), "=SUM(A1:A7)");
}

#[test]
fn delete_several_rows_overlapping_the_end() {
    check("=SUM(A1:A10)", Op::DeleteRows(8, 5), "=SUM(A1:A7)");
    check("=SUM(A3:A10)", Op::DeleteRows(9, 2), "=SUM(A3:A8)");
    check("=SUM(A1:A10)", Op::DeleteRows(10, 3), "=SUM(A1:A9)");
}

#[test]
fn delete_several_rows_overlapping_the_whole_range() {
    check("=SUM(A3:A8)", Op::DeleteRows(1, 19), "=SUM(#REF!)");
    check("=SUM(A3:A8)", Op::DeleteRows(3, 6), "=SUM(#REF!)");
    check("=SUM(A3:A8)", Op::DeleteRows(2, 8), "=SUM(#REF!)");
    check("=SUM(A3:A8)", Op::DeleteRows(3, 5), "=SUM(A3:A3)");
}

#[test]
fn delete_several_columns_overlapping_start_end_and_both() {
    check("=SUM(C2:H2)", Op::DeleteColumns(1, 4), "=SUM(A2:D2)");
    check("=SUM(C2:H2)", Op::DeleteColumns(7, 3), "=SUM(C2:F2)");
    check("=SUM(C2:H2)", Op::DeleteColumns(2, 8), "=SUM(#REF!)");
    check("=SUM(C2:H2)", Op::DeleteColumns(3, 6), "=SUM(#REF!)");
}

#[test]
fn a_range_is_ref_only_when_all_of_it_is_deleted() {
    check("=SUM(A2:A3)", Op::DeleteRows(2, 2), "=SUM(#REF!)");
    check("=SUM(A2:A2)", Op::DeleteRows(2, 1), "=SUM(#REF!)");
    check("=SUM(B2:C2)", Op::DeleteColumns(2, 2), "=SUM(#REF!)");
}

#[test]
fn a_single_cell_reference_to_a_deleted_cell_is_ref() {
    check("=A2+1", Op::DeleteRows(2, 1), "=#REF!+1");
    check("=A2+1", Op::DeleteRows(1, 3), "=#REF!+1");
    check("=B2+1", Op::DeleteColumns(2, 1), "=#REF!+1");
    check("=A5", Op::DeleteRows(1, 2), "=A3");
}

#[test]
fn absolute_and_mixed_references() {
    check("=SUM($A$1:$A$5)", Op::DeleteRows(1, 1), "=SUM($A$1:$A$4)");
    check("=SUM($A$1:$A$5)", Op::DeleteRows(5, 1), "=SUM($A$1:$A$4)");
    check("=SUM(A$1:A5)", Op::DeleteRows(1, 1), "=SUM(A$1:A4)");
    check("=SUM(A$1:A5)", Op::DeleteRows(5, 1), "=SUM(A$1:A4)");
    check("=SUM($A1:$A5)", Op::DeleteRows(4, 2), "=SUM($A1:$A3)");
    check(
        "=SUM($B$2:$D$2)",
        Op::DeleteColumns(2, 1),
        "=SUM($B$2:$C$2)",
    );
    check(
        "=SUM($B$2:$D$2)",
        Op::DeleteColumns(4, 1),
        "=SUM($B$2:$C$2)",
    );
    check("=SUM(B$2:$D2)", Op::DeleteColumns(2, 2), "=SUM(B$2:$B2)");
    check("=SUM($B$2:$D$2)", Op::DeleteColumns(2, 3), "=SUM(#REF!)");
}

#[test]
fn relative_references_to_the_left_and_above_the_cell() {
    // J20 is below and to the right of the range
    check("=SUM(H18:H19)", Op::DeleteRows(18, 1), "=SUM(H18:H18)");
    check("=SUM(H18:I18)", Op::DeleteColumns(9, 1), "=SUM(H18:H18)");
}

#[test]
fn references_to_other_sheets() {
    // The formula is on the second sheet, rows are deleted on the first
    check_on_sheet(
        1,
        "=SUM(Sheet1!A1:A5)",
        Op::DeleteRows(1, 1),
        "=SUM(Sheet1!A1:A4)",
    );
    check_on_sheet(
        1,
        "=SUM(Sheet1!A1:A5)",
        Op::DeleteRows(5, 1),
        "=SUM(Sheet1!A1:A4)",
    );
    check_on_sheet(
        1,
        "=SUM(Sheet1!B2:D2)",
        Op::DeleteColumns(2, 1),
        "=SUM(Sheet1!B2:C2)",
    );
    check_on_sheet(
        1,
        "=SUM(Sheet1!B2:D2)",
        Op::DeleteColumns(4, 1),
        "=SUM(Sheet1!B2:C2)",
    );
    check_on_sheet(1, "=SUM(Sheet1!A1:A5)", Op::DeleteRows(1, 5), "=SUM(#REF!)");
    check_on_sheet(1, "=Sheet1!A1", Op::DeleteRows(1, 1), "=#REF!");
    // The other way around
    check(
        "=SUM(Sheet2!A1:A5)",
        Op::DeleteRows(1, 1),
        "=SUM(Sheet2!A1:A5)",
    );
    check(
        "=SUM(Sheet2!A1:A5)",
        Op::DeleteColumns(1, 1),
        "=SUM(Sheet2!A1:A5)",
    );
}

#[test]
fn whole_column_and_whole_row_ranges() {
    // Deleting rows does not touch whole columns and vice versa
    check("=SUM(A:A)", Op::DeleteRows(3, 2), "=SUM(A:A)");
    check("=SUM(2:2)", Op::DeleteColumns(1, 2), "=SUM(2:2)");
    check("=SUM(A:C)", Op::DeleteRows(1, 1), "=SUM(A:C)");
    // Deleting the columns of a whole-column range
    check("=SUM(A:A)", Op::DeleteColumns(1, 1), "=SUM(#REF!)");
    check("=SUM(B:B)", Op::DeleteColumns(1, 1), "=SUM(A:A)");
    check("=SUM(A:C)", Op::DeleteColumns(2, 1), "=SUM(A:B)");
    check("=SUM(A:C)", Op::DeleteColumns(1, 1), "=SUM(A:B)");
    check("=SUM(A:C)", Op::DeleteColumns(3, 1), "=SUM(A:B)");
    check("=SUM(B:D)", Op::DeleteColumns(1, 3), "=SUM(A:A)");
    check("=SUM(A:C)", Op::DeleteColumns(1, 3), "=SUM(#REF!)");
    // Deleting the rows of a whole-row range
    check("=SUM(2:2)", Op::DeleteRows(2, 1), "=SUM(#REF!)");
    check("=SUM(1:3)", Op::DeleteRows(2, 1), "=SUM(1:2)");
    check("=SUM(1:3)", Op::DeleteRows(1, 1), "=SUM(1:2)");
    check("=SUM(1:3)", Op::DeleteRows(3, 1), "=SUM(1:2)");
    check("=SUM(1:3)", Op::DeleteRows(1, 3), "=SUM(#REF!)");
    // Other sheet
    check_on_sheet(
        1,
        "=SUM(Sheet1!A:C)",
        Op::DeleteColumns(3, 1),
        "=SUM(Sheet1!A:B)",
    );
    check_on_sheet(
        1,
        "=SUM(Sheet1!1:3)",
        Op::DeleteRows(1, 1),
        "=SUM(Sheet1!1:2)",
    );
}

#[test]
fn insert_rows_and_columns_are_undone_exactly() {
    check("=SUM(A1:A5)", Op::InsertRows(1, 2), "=SUM(A3:A7)");
    check("=SUM(A1:A5)", Op::InsertRows(3, 2), "=SUM(A1:A7)");
    check("=SUM(A1:A5)", Op::InsertRows(6, 2), "=SUM(A1:A5)");
    check("=SUM($B$2:D2)", Op::InsertColumns(2, 1), "=SUM($C$2:E2)");
    check("=SUM(B2:D2)", Op::InsertColumns(3, 2), "=SUM(B2:F2)");
    check("=A1+B2", Op::InsertRows(1, 1), "=A2+B3");
    check_on_sheet(
        1,
        "=SUM(Sheet1!A1:A5)",
        Op::InsertRows(1, 1),
        "=SUM(Sheet1!A2:A6)",
    );
}

#[test]
fn the_values_follow_the_shrunk_range() {
    let mut model = new_empty_user_model();
    for row in 1..=5 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
    }
    model.set_user_input(0, 10, 3, "=SUM(A1:A5)").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 10, 3).unwrap(), "15");
    // The formula moves up with each deletion
    model.delete_rows(0, 1, 1).unwrap();
    assert_eq!(model.get_cell_content(0, 9, 3).unwrap(), "=SUM(A1:A4)");
    assert_eq!(model.get_formatted_cell_value(0, 9, 3).unwrap(), "14");
    model.delete_rows(0, 4, 1).unwrap();
    assert_eq!(model.get_cell_content(0, 8, 3).unwrap(), "=SUM(A1:A3)");
    assert_eq!(model.get_formatted_cell_value(0, 8, 3).unwrap(), "9");
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 9, 3).unwrap(), "14");
    model.undo().unwrap();
    assert_eq!(model.get_cell_content(0, 10, 3).unwrap(), "=SUM(A1:A5)");
    assert_eq!(model.get_formatted_cell_value(0, 10, 3).unwrap(), "15");
    model.redo().unwrap();
    model.redo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 8, 3).unwrap(), "9");
}

#[test]
fn undo_restores_every_formula_that_was_rewritten() {
    let mut model = new_empty_user_model();
    model.new_sheet().unwrap();
    let formulas = [
        (0, 10, 5, "=SUM(A1:A5)"),
        (0, 11, 5, "=A1+A5"),
        (0, 12, 5, "=SUM(#REF!:A2)"),
        (0, 30, 5, "=SUM($A$2:A$4)"),
        (1, 1, 1, "=SUM(Sheet1!A1:A5)"),
        (1, 2, 1, "=Sheet1!A1"),
        (1, 3, 1, "=SUM(Sheet1!A1:A5)*2"),
    ];
    for (sheet, row, column, formula) in formulas {
        model.set_user_input(sheet, row, column, formula).unwrap();
    }
    model.delete_rows(0, 1, 2).unwrap();
    model.insert_rows(0, 2, 1).unwrap();
    model.delete_columns(0, 1, 1).unwrap();
    model.undo().unwrap();
    model.undo().unwrap();
    model.undo().unwrap();
    // Cells that did not move after undoing everything
    assert_eq!(
        model.get_cell_content(1, 1, 1).unwrap(),
        "=SUM(Sheet1!A1:A5)"
    );
    assert_eq!(model.get_cell_content(1, 2, 1).unwrap(), "=Sheet1!A1");
    assert_eq!(
        model.get_cell_content(1, 3, 1).unwrap(),
        "=SUM(Sheet1!A1:A5)*2"
    );
    for (sheet, row, column, formula) in formulas {
        assert_eq!(model.get_cell_content(sheet, row, column).unwrap(), formula);
    }
    model.redo().unwrap();
    model.redo().unwrap();
    model.redo().unwrap();
    model.undo().unwrap();
    model.undo().unwrap();
    model.undo().unwrap();
    for (sheet, row, column, formula) in formulas {
        assert_eq!(model.get_cell_content(sheet, row, column).unwrap(), formula);
    }
}

fn names(model: &UserModel) -> Vec<(String, Option<u32>, String)> {
    model.get_defined_name_list()
}

fn check_name(formula: &str, op: Op, expected: &str) {
    let mut model = two_sheets();
    for row in 1..=5 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
    }
    model.new_defined_name("Rng", None, formula).unwrap();
    model.new_defined_name("Local", Some(1), formula).unwrap();
    let setup = model.flush_send_queue();
    let mut remote = new_empty_user_model();
    remote.apply_external_diffs(&setup).unwrap();

    let original = names(&model);
    assert_eq!(original[0].2, formula);
    op.apply(&mut model, 0);
    let step = model.flush_send_queue();
    let after = names(&model);
    assert_eq!(after[0].2, expected);
    assert_eq!(after[1].2, expected);
    assert_eq!(after[1].1, Some(1));

    model.undo().unwrap();
    assert_eq!(names(&model), original);
    let undo = model.flush_send_queue();
    model.redo().unwrap();
    assert_eq!(names(&model), after);
    let redo = model.flush_send_queue();

    remote.apply_external_diffs(&step).unwrap();
    assert_eq!(names(&remote), after);
    remote.apply_external_diffs(&undo).unwrap();
    assert_eq!(names(&remote), original);
    remote.apply_external_diffs(&redo).unwrap();
    assert_eq!(names(&remote), after);
    remote.undo_external_diffs(&redo).unwrap();
    assert_eq!(names(&remote), original);
}

#[test]
fn defined_names_with_a_range_shrink() {
    check_name("Sheet1!$A$1:$A$5", Op::DeleteRows(1, 1), "Sheet1!$A$1:$A$4");
    check_name("Sheet1!$A$1:$A$5", Op::DeleteRows(5, 1), "Sheet1!$A$1:$A$4");
    check_name("Sheet1!$A$1:$A$5", Op::DeleteRows(2, 2), "Sheet1!$A$1:$A$3");
    check_name("Sheet1!$A$1:$A$5", Op::DeleteRows(4, 5), "Sheet1!$A$1:$A$3");
    check_name(
        "Sheet1!$B$2:$D$2",
        Op::DeleteColumns(2, 1),
        "Sheet1!$B$2:$C$2",
    );
    check_name(
        "Sheet1!$B$2:$D$2",
        Op::DeleteColumns(4, 1),
        "Sheet1!$B$2:$C$2",
    );
    check_name(
        "Sheet1!$B$2:$D$2",
        Op::DeleteColumns(1, 2),
        "Sheet1!$A$2:$B$2",
    );
}

#[test]
fn defined_names_with_a_deleted_range_or_cell_are_ref() {
    check_name("Sheet1!$A$1:$A$5", Op::DeleteRows(1, 5), "#REF!");
    check_name("Sheet1!$A$2", Op::DeleteRows(2, 1), "#REF!");
    check_name("Sheet1!$B$2:$D$2", Op::DeleteColumns(2, 3), "#REF!");
}

#[test]
fn defined_names_move_when_rows_or_columns_are_inserted() {
    check_name("Sheet1!$A$1:$A$5", Op::InsertRows(1, 2), "Sheet1!$A$3:$A$7");
    check_name("Sheet1!$A$1:$A$5", Op::InsertRows(3, 1), "Sheet1!$A$1:$A$6");
    check_name(
        "Sheet1!$B$2:$D$2",
        Op::InsertColumns(1, 1),
        "Sheet1!$C$2:$E$2",
    );
}

#[test]
fn defined_names_on_other_sheets_are_not_touched() {
    check_name("Sheet2!$A$1:$A$5", Op::DeleteRows(1, 1), "Sheet2!$A$1:$A$5");
}

#[test]
fn a_formula_using_a_defined_name_gets_the_new_value() {
    let mut model = new_empty_user_model();
    for row in 1..=5 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
    }
    model
        .new_defined_name("Rng", None, "Sheet1!$A$1:$A$5")
        .unwrap();
    model.set_user_input(0, 10, 3, "=SUM(Rng)").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 10, 3).unwrap(), "15");
    model.delete_rows(0, 1, 1).unwrap();
    assert_eq!(model.get_cell_content(0, 9, 3).unwrap(), "=SUM(Rng)");
    assert_eq!(model.get_formatted_cell_value(0, 9, 3).unwrap(), "14");
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 10, 3).unwrap(), "15");
}

#[test]
fn the_undo_diff_of_a_delete_is_replayed_by_an_older_model() {
    // Old queues have no `RestoreFormulas`: a delete without rewrites does not push it
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.delete_rows(0, 1, 1).unwrap();
    let bytes = model.flush_send_queue();
    let mut remote = new_empty_user_model();
    remote.apply_external_diffs(&bytes).unwrap();
    assert_eq!(remote.get_cell_content(0, 1, 1).unwrap(), "");
}
