#![allow(clippy::unwrap_used)]
// 3.14159 is an input Excel's documentation uses, not an approximation of pi
#![allow(clippy::approx_constant)]

use crate::number_format::format_number;
use crate::test::util::new_empty_model;

fn f(value: f64, format: &str) -> String {
    format_number(value, format, "en").text
}

// The examples of Excel's documentation of number formats, and what Excel shows for the others
#[test]
fn fractions_with_one_digit() {
    assert_eq!(f(1.25, "# ?/?"), "1 1/4");
    assert_eq!(f(1.5, "# ?/?"), "1 1/2");
    assert_eq!(f(0.75, "# ?/?"), " 3/4");
    assert_eq!(f(3.14159, "# ?/?"), "3 1/7");
    assert_eq!(f(0.333333, "# ?/?"), " 1/3");
    assert_eq!(f(-1.25, "# ?/?"), "-1 1/4");
    // A whole number leaves the room of the fraction
    assert_eq!(f(2.0, "# ?/?"), "2    ");
    // It rounds up to the next whole number
    assert_eq!(f(0.99, "# ?/?"), "1    ");
}

#[test]
fn fractions_without_whole_part_are_improper() {
    assert_eq!(f(1.25, "?/?"), "5/4");
    assert_eq!(f(2.5, "?/?"), "5/2");
    assert_eq!(f(0.25, "?/?"), "1/4");
    assert_eq!(f(-2.5, "?/?"), "-5/2");
    assert_eq!(f(0.0, "?/?"), "0/1");
}

#[test]
fn fractions_with_two_and_three_digits() {
    assert_eq!(f(3.14159, "# ??/??"), "3 14/99");
    assert_eq!(f(1.25, "# ??/??"), "1  1/4 ");
    assert_eq!(f(3.14159, "# ???/???"), "3  16/113");
    assert_eq!(f(0.5, "# ??/??"), "  1/2 ");
}

#[test]
fn fractions_with_a_fixed_denominator() {
    assert_eq!(f(1.25, "# ?/8"), "1 2/8");
    assert_eq!(f(1.5, "# ?/8"), "1 4/8");
    assert_eq!(f(3.14159, "# ?/8"), "3 1/8");
    assert_eq!(f(3.14159, "# ??/16"), "3  2/16");
    assert_eq!(f(0.3, "# ?/8"), " 2/8");
    assert_eq!(f(1.0, "# ?/4"), "1    ");
    assert_eq!(f(2.9, "# ?/4"), "3    ");
    assert_eq!(f(1.25, "?/4"), "5/4");
}

#[test]
fn fractions_with_text_and_zero_placeholders() {
    assert_eq!(f(1.5, "# ?/? \"pt\""), "1 1/2 pt");
    assert_eq!(f(1.5, "#,##0 ?/?"), "1 1/2");
    assert_eq!(f(1234.5, "#,##0 ?/?"), "1,234 1/2");
    assert_eq!(f(1.5, "0 0/0"), "1 1/2");
    // Two sections: the second is for negative numbers
    assert_eq!(f(-1.5, "# ?/?;(# ?/?)"), "(1 1/2)");
}

#[test]
fn a_digit_that_is_not_in_a_fraction_is_an_error() {
    assert_eq!(f(1.0, "0 5"), "#VALUE!");
    // A slash in a date is as before
    assert_eq!(f(44927.0, "d/m/yyyy"), "1/1/2023");
}

#[test]
fn text_format_on_a_number_shows_it_as_typed() {
    assert_eq!(f(5.0, "@"), "5");
    assert_eq!(f(5.5, "@"), "5.5");
    assert_eq!(f(1234.5678, "@"), "1234.5678");
    assert_eq!(f(0.1, "@"), "0.1");
    assert_eq!(f(-12.25, "@"), "-12.25");
    assert_eq!(f(5.0, "\"x\"@"), "x5");
    assert_eq!(f(5.5, "@\" kg\""), "5.5 kg");
    assert_eq!(f(0.0, "@"), "0");
    assert_eq!(f(1e-10, "@"), "1E-10");
}

#[test]
fn text_function_and_cells() {
    let mut model = new_empty_model();
    model
        .set_user_input(0, 1, 1, "=TEXT(1.25,\"# ?/?\")".to_string())
        .unwrap();
    model
        .set_user_input(0, 2, 1, "=TEXT(3.14159,\"# ??/??\")".to_string())
        .unwrap();
    model
        .set_user_input(0, 3, 1, "=TEXT(2.5,\"@\")".to_string())
        .unwrap();
    model.evaluate();
    assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "1 1/4");
    assert_eq!(model.get_formatted_cell_value(0, 2, 1).unwrap(), "3 14/99");
    assert_eq!(model.get_formatted_cell_value(0, 3, 1).unwrap(), "2.5");
}
