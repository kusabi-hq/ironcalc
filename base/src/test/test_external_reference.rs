#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

#[test]
fn external_reference_is_ref_error() {
    let mut model = new_empty_model();
    model._set("A1", "=[1]Sheet1!A1");
    model._set("A2", "=[1]Sheet1!A1+1");
    model._set("A3", "=SUM([Book2.xlsx]Sheet1!A1:A3)");
    model._set("A4", "=[1]!MyName");
    model.evaluate();

    assert_eq!(model._get_text("A1"), "#REF!");
    assert_eq!(model._get_text("A2"), "#REF!");
    assert_eq!(model._get_text("A3"), "#REF!");
    assert_eq!(model._get_text("A4"), "#REF!");
    // The formula is kept as it was
    assert_eq!(model._get_formula("A1"), "=[1]Sheet1!A1");
    assert_eq!(model._get_formula("A3"), "=SUM([Book2.xlsx]Sheet1!A1:A3)");
}

#[test]
fn other_parse_errors_are_still_errors() {
    let mut model = new_empty_model();
    model._set("A1", "=[");
    model._set("A2", "=1+");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "#ERROR!");
    assert_eq!(model._get_text("A2"), "#ERROR!");
}
