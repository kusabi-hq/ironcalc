#![allow(clippy::unwrap_used)]

use crate::expressions::types::Area;
use crate::test::util::new_empty_model;
use crate::{Model, UserModel};

fn cell(row: i32, column: i32) -> Area {
    Area {
        sheet: 0,
        row,
        column,
        width: 1,
        height: 1,
    }
}

fn value(model: &UserModel, row: i32, column: i32) -> String {
    model.get_formatted_cell_value(0, row, column).unwrap()
}

#[test]
fn only_dependents_change() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=A1*2");
    model._set("C1", "=B1+1");
    model._set("A2", "5");
    model._set("B2", "=A2*2");
    model.evaluate();
    assert!(!model.evaluate_changes(&[]));
    model._set("A1", "10");
    // Not listed as changed: stays as it is
    model._set("A2", "6");
    assert!(model.evaluate_changes(&[cell(1, 1)]));
    assert_eq!(model._get_text("B1"), "20");
    assert_eq!(model._get_text("C1"), "21");
    assert_eq!(model._get_text("B2"), "10");
}

#[test]
fn changed_formula_reads_new_inputs() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("B1", "=A1");
    model._set("C1", "=B1*10");
    model.evaluate();
    assert!(!model.evaluate_changes(&[]));
    model._set("B1", "=A2");
    assert!(model.evaluate_changes(&[cell(1, 2)]));
    assert_eq!(model._get_text("C1"), "20");
    // The graph follows the new formula
    model._set("A2", "3");
    assert!(model.evaluate_changes(&[cell(2, 1)]));
    assert_eq!(model._get_text("C1"), "30");
    model._set("A1", "100");
    assert!(model.evaluate_changes(&[cell(1, 1)]));
    assert_eq!(model._get_text("C1"), "30");
}

#[test]
fn whole_column_and_cleared_area() {
    let mut model = new_empty_model();
    for row in 1..=5 {
        model._set(&format!("A{row}"), &format!("{row}"));
    }
    model._set("C1", "=SUM(A:A)");
    model._set("C2", "=COUNT(A1:A5)");
    model.evaluate();
    assert!(!model.evaluate_changes(&[]));
    model._set("A100000", "100");
    assert!(model.evaluate_changes(&[cell(100_000, 1)]));
    assert_eq!(model._get_text("C1"), "115");
    let area = Area {
        sheet: 0,
        row: 1,
        column: 1,
        width: 1,
        height: 3,
    };
    model.range_clear_contents(&area).unwrap();
    assert!(model.evaluate_changes(&[area]));
    assert_eq!(model._get_text("C1"), "109");
    assert_eq!(model._get_text("C2"), "2");
}

#[test]
fn cycle_made_and_broken() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=A1+1");
    model._set("C1", "=B1+1");
    model.evaluate();
    assert!(!model.evaluate_changes(&[]));
    model._set("A1", "=C1");
    assert!(model.evaluate_changes(&[cell(1, 1)]));
    assert_eq!(model._get_text("A1"), "#CIRC!");
    assert_eq!(model._get_text("C1"), "#CIRC!");
    model._set("A1", "5");
    assert!(model.evaluate_changes(&[cell(1, 1)]));
    assert_eq!(model._get_text("B1"), "6");
    assert_eq!(model._get_text("C1"), "7");
}

#[test]
fn volatile_runs_on_every_change() {
    let mut model = new_empty_model();
    model._set("A1", "=RAND()");
    model._set("B1", "=A1+1");
    model.evaluate();
    assert!(!model.evaluate_changes(&[]));
    let rand = model._get_text("A1");
    model._set("D1", "x");
    assert!(model.evaluate_changes(&[cell(1, 4)]));
    assert_ne!(model._get_text("A1"), rand);
}

#[test]
fn dynamic_arrays() {
    let mut model = new_empty_model();
    model._set("A1", "3");
    model._set("B1", "=SEQUENCE(A1)");
    model._set("C1", "=SUM(B1:B5)");
    model._set("D1", "=B4");
    model.evaluate();
    assert!(!model.evaluate_changes(&[]));
    assert_eq!(model._get_text("C1"), "6");
    // The array grows: D1 reads a cell it did not write before
    model._set("A1", "4");
    assert!(model.evaluate_changes(&[cell(1, 1)]));
    assert_eq!(model._get_text("C1"), "10");
    assert_eq!(model._get_text("D1"), "4");
    // Blocked
    model._set("B3", "x");
    assert!(model.evaluate_changes(&[cell(3, 2)]));
    assert_eq!(model._get_text("B1"), "#SPILL!");
    assert_eq!(model._get_text("C1"), "#SPILL!");
    // Unblocked
    model.range_clear_contents(&cell(3, 2)).unwrap();
    assert!(model.evaluate_changes(&[cell(3, 2)]));
    assert_eq!(model._get_text("B1"), "1");
    assert_eq!(model._get_text("C1"), "10");
    // Shrinks
    model._set("A1", "2");
    assert!(model.evaluate_changes(&[cell(1, 1)]));
    assert_eq!(model._get_text("C1"), "3");
    assert_eq!(model._get_text("D1"), "0");
}

#[test]
fn indirect_is_volatile() {
    let mut model = new_empty_model();
    model._set("A1", "=INDIRECT(\"C1\")*2");
    model._set("C1", "1");
    model.evaluate();
    assert!(!model.evaluate_changes(&[]));
    model._set("C1", "2");
    model._set("D1", "x");
    model.evaluate_changes(&[cell(1, 4)]);
    assert_eq!(model._get_text("A1"), "4");
}

#[test]
fn long_chain() {
    let mut model: Model = new_empty_model();
    model._set("A1", "1");
    for row in 2..=2000 {
        model._set(&format!("A{row}"), &format!("=A{}+1", row - 1));
    }
    model.evaluate();
    assert!(!model.evaluate_changes(&[]));
    model._set("A1", "10");
    assert!(model.evaluate_changes(&[cell(1, 1)]));
    assert_eq!(model._get_text("A2000"), "2009");
}

#[test]
fn user_model_cross_sheet_and_undo() {
    let mut model = UserModel::from_model(new_empty_model());
    model.new_sheet().unwrap();
    model.set_user_input(1, 1, 1, "2").unwrap();
    model.set_user_input(0, 1, 1, "=Sheet2!A1*3").unwrap();
    model.set_user_input(0, 1, 2, "=A1+1").unwrap();
    assert_eq!(value(&model, 1, 2), "7");
    model.set_user_input(1, 1, 1, "4").unwrap();
    assert_eq!(value(&model, 1, 1), "12");
    assert_eq!(value(&model, 1, 2), "13");
    model.undo().unwrap();
    assert_eq!(value(&model, 1, 2), "7");
    model.redo().unwrap();
    assert_eq!(value(&model, 1, 2), "13");
    // A structural change is evaluated in full, and the graph follows it
    model.insert_rows(0, 1, 1).unwrap();
    assert_eq!(value(&model, 2, 2), "13");
    model.set_user_input(1, 1, 1, "1").unwrap();
    assert_eq!(value(&model, 2, 2), "4");
}

#[test]
fn user_model_paused() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, 1, 2, "=A1*2").unwrap();
    model.pause_evaluation();
    model.set_user_input(0, 1, 1, "2").unwrap();
    model.set_user_input(0, 2, 1, "=B1+1").unwrap();
    model.resume_evaluation();
    model.evaluate();
    assert_eq!(value(&model, 1, 2), "4");
    assert_eq!(value(&model, 2, 1), "5");
}

#[test]
fn lambda_array_blocked() {
    let mut model = new_empty_model();
    model._set("A1", "=MAKEARRAY(3,3,LAMBDA(x,y,x*y))");
    model.evaluate();
    assert!(!model.evaluate_changes(&[]));
    assert_eq!(model._get_text("C3"), "9");
    model._set("A2", "blocker");
    assert!(model.evaluate_changes(&[cell(2, 1)]));
    assert_eq!(model._get_text("A1"), "#SPILL!");
}
