#![allow(clippy::unwrap_used)]

//! A reference given as text moves as the formulas of the cells do.

use crate::test::user_model::util::new_empty_user_model;
use crate::ReferenceChange::{DeleteColumns, DeleteRows, InsertColumns, InsertRows};
use crate::{ReferenceChange, UserModel};

fn model<'a>() -> UserModel<'a> {
    let mut model = new_empty_user_model();
    model.new_sheet().unwrap();
    model.rename_sheet(1, "Mein Blatt").unwrap();
    model
}

fn moved(model: &UserModel, reference: &str, change: ReferenceChange) -> String {
    model.displace_reference(reference, 0, &change).unwrap()
}

#[test]
fn deleting_the_first_or_last_row_shrinks_the_range() {
    let m = model();
    let r = "Sheet1!$B$2:$B$13";
    assert_eq!(
        moved(
            &m,
            r,
            DeleteRows {
                sheet: 0,
                row: 2,
                count: 1
            }
        ),
        "Sheet1!$B$2:$B$12"
    );
    assert_eq!(
        moved(
            &m,
            r,
            DeleteRows {
                sheet: 0,
                row: 13,
                count: 1
            }
        ),
        "Sheet1!$B$2:$B$12"
    );
    assert_eq!(
        moved(
            &m,
            r,
            DeleteRows {
                sheet: 0,
                row: 1,
                count: 3
            }
        ),
        "Sheet1!$B$1:$B$10"
    );
    assert_eq!(
        moved(
            &m,
            r,
            DeleteRows {
                sheet: 0,
                row: 12,
                count: 5
            }
        ),
        "Sheet1!$B$2:$B$11"
    );
    // Rows in the middle
    assert_eq!(
        moved(
            &m,
            r,
            DeleteRows {
                sheet: 0,
                row: 5,
                count: 2
            }
        ),
        "Sheet1!$B$2:$B$11"
    );
    // Rows below are no business of the range
    assert_eq!(
        moved(
            &m,
            r,
            DeleteRows {
                sheet: 0,
                row: 14,
                count: 2
            }
        ),
        r
    );
}

#[test]
fn deleting_all_of_it_is_ref() {
    let m = model();
    assert_eq!(
        moved(
            &m,
            "Sheet1!B2:B13",
            DeleteRows {
                sheet: 0,
                row: 1,
                count: 20
            }
        ),
        "#REF!"
    );
    assert_eq!(
        moved(
            &m,
            "Sheet1!B2:B13",
            DeleteRows {
                sheet: 0,
                row: 2,
                count: 12
            }
        ),
        "#REF!"
    );
    assert_eq!(
        moved(
            &m,
            "Sheet1!C5",
            DeleteRows {
                sheet: 0,
                row: 5,
                count: 1
            }
        ),
        "#REF!"
    );
    assert_eq!(
        moved(
            &m,
            "Sheet1!B2:D3",
            DeleteColumns {
                sheet: 0,
                column: 2,
                count: 3
            }
        ),
        "#REF!"
    );
}

#[test]
fn inserting_grows_or_shifts_the_range() {
    let m = model();
    let r = "Sheet1!$B$2:$B$13";
    // Inside: it grows
    assert_eq!(
        moved(
            &m,
            r,
            InsertRows {
                sheet: 0,
                row: 5,
                count: 3
            }
        ),
        "Sheet1!$B$2:$B$16"
    );
    // At its first row: it moves down whole
    assert_eq!(
        moved(
            &m,
            r,
            InsertRows {
                sheet: 0,
                row: 2,
                count: 2
            }
        ),
        "Sheet1!$B$4:$B$15"
    );
    // After its last row: nothing changes
    assert_eq!(
        moved(
            &m,
            r,
            InsertRows {
                sheet: 0,
                row: 14,
                count: 2
            }
        ),
        r
    );
    // Columns
    assert_eq!(
        moved(
            &m,
            "Sheet1!B2:D2",
            InsertColumns {
                sheet: 0,
                column: 3,
                count: 1
            }
        ),
        "Sheet1!B2:E2"
    );
    assert_eq!(
        moved(
            &m,
            "Sheet1!B2:D2",
            InsertColumns {
                sheet: 0,
                column: 1,
                count: 2
            }
        ),
        "Sheet1!D2:F2"
    );
    assert_eq!(
        moved(
            &m,
            "Sheet1!B2:D2",
            DeleteColumns {
                sheet: 0,
                column: 2,
                count: 1
            }
        ),
        "Sheet1!B2:C2"
    );
}

#[test]
fn another_sheet_is_left_alone() {
    let m = model();
    let r = "'Mein Blatt'!$B$2:$B$13";
    assert_eq!(
        moved(
            &m,
            r,
            DeleteRows {
                sheet: 0,
                row: 2,
                count: 3
            }
        ),
        r
    );
    assert_eq!(
        moved(
            &m,
            r,
            DeleteRows {
                sheet: 1,
                row: 2,
                count: 3
            }
        ),
        "'Mein Blatt'!$B$2:$B$10"
    );
    // A reference without a sheet is on the home sheet
    assert_eq!(
        m.displace_reference(
            "B2:B13",
            1,
            &DeleteRows {
                sheet: 1,
                row: 2,
                count: 3
            }
        )
        .unwrap(),
        "B2:B10"
    );
    assert_eq!(
        m.displace_reference(
            "B2:B13",
            0,
            &DeleteRows {
                sheet: 1,
                row: 2,
                count: 3
            }
        )
        .unwrap(),
        "B2:B13"
    );
}

#[test]
fn whole_columns_and_rows() {
    let m = model();
    assert_eq!(
        moved(
            &m,
            "Sheet1!B:B",
            DeleteRows {
                sheet: 0,
                row: 2,
                count: 3
            }
        ),
        "Sheet1!B:B"
    );
    assert_eq!(
        moved(
            &m,
            "Sheet1!B:B",
            InsertColumns {
                sheet: 0,
                column: 1,
                count: 1
            }
        ),
        "Sheet1!C:C"
    );
    assert_eq!(
        moved(
            &m,
            "Sheet1!3:5",
            DeleteRows {
                sheet: 0,
                row: 4,
                count: 1
            }
        ),
        "Sheet1!3:4"
    );
}

#[test]
fn what_is_not_a_reference_or_a_change_is_refused() {
    let m = model();
    let change = DeleteRows {
        sheet: 0,
        row: 1,
        count: 1,
    };
    assert!(m.displace_reference("SUM(A1:A3)", 0, &change).is_err());
    assert!(m.displace_reference("nonsense", 0, &change).is_err());
    assert!(m.displace_reference("A1", 7, &change).is_err());
    assert!(m
        .displace_reference(
            "A1",
            0,
            &DeleteRows {
                sheet: 0,
                row: 1,
                count: 0
            }
        )
        .is_err());
}

/// The same answer as the formulas of the cells get from the real delete and insert
#[test]
fn the_same_as_a_formula_in_a_cell() {
    let cases = [
        (
            "Sheet1!$B$2:$B$13",
            DeleteRows {
                sheet: 0,
                row: 2,
                count: 1,
            },
        ),
        (
            "Sheet1!$B$2:$B$13",
            DeleteRows {
                sheet: 0,
                row: 13,
                count: 4,
            },
        ),
        (
            "Sheet1!B2:D6",
            DeleteColumns {
                sheet: 0,
                column: 4,
                count: 1,
            },
        ),
        (
            "Sheet1!B2:B13",
            InsertRows {
                sheet: 0,
                row: 6,
                count: 2,
            },
        ),
        (
            "Sheet1!B2:B13",
            InsertRows {
                sheet: 0,
                row: 2,
                count: 2,
            },
        ),
        (
            "Sheet1!B2:D6",
            InsertColumns {
                sheet: 0,
                column: 3,
                count: 1,
            },
        ),
    ];
    for (reference, change) in cases {
        let mut m = model();
        m.new_defined_name("Rng", None, reference).unwrap();
        let expected = m.displace_reference(reference, 0, &change).unwrap();
        match change {
            DeleteRows { row, count, .. } => m.delete_rows(0, row, count).unwrap(),
            DeleteColumns { column, count, .. } => m.delete_columns(0, column, count).unwrap(),
            InsertRows { row, count, .. } => m.insert_rows(0, row, count).unwrap(),
            InsertColumns { column, count, .. } => m.insert_columns(0, column, count).unwrap(),
        }
        let names = m.get_defined_name_list();
        let formula = &names.iter().find(|n| n.0 == "Rng").unwrap().2;
        assert_eq!(formula.trim_start_matches('='), expected, "{reference}");
    }
}
