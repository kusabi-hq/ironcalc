#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;
use crate::types::Cell;

fn is_plain_formula(model: &crate::Model, row: i32, column: i32) -> bool {
    matches!(
        model
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(row, column)
            .as_deref(),
        Some(Cell::CellFormula { .. })
    )
}

#[test]
fn unknown_function_is_not_dynamic() {
    let mut model = new_empty_model();
    model._set("A1", "=FOOBAR(1)");
    model._set("A2", "=FOOBAR(B1:B3)+1");
    model._set("A3", "=SUM(FOOBAR(1), 2)");
    model.evaluate();

    assert_eq!(model._get_text("A1"), "#NAME?");
    assert_eq!(model._get_text("A2"), "#NAME?");
    assert_eq!(model._get_text("A3"), "#NAME?");
    assert!(is_plain_formula(&model, 1, 1));
    assert!(is_plain_formula(&model, 2, 1));
    assert!(is_plain_formula(&model, 3, 1));
}

#[test]
fn unknown_function_with_a_range_is_still_dynamic() {
    let mut model = new_empty_model();
    // The range makes the formula an array, whatever FOOBAR is
    model._set("A1", "=FOOBAR(1)+B1:B3");
    model.evaluate();
    assert!(!is_plain_formula(&model, 1, 1));
}

#[test]
fn defined_name_lambda_is_dynamic() {
    let mut model = new_empty_model();
    model
        .new_defined_name("MYSEQ", None, "=LAMBDA(n, SEQUENCE(n))")
        .unwrap();
    model._set("A1", "=MYSEQ(3)");
    model.evaluate();
    assert!(!is_plain_formula(&model, 1, 1));
    assert_eq!(model._get_text("A1"), "1");
    assert_eq!(model._get_text("A3"), "3");
}
