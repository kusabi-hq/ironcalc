#![allow(clippy::unwrap_used)]

//! The filter of a sheet: every kind of condition, two columns together, applying again after
//! an edit, the list of values, and the history.

use crate::expressions::types::Area;
use crate::mock_time;
use crate::test::user_model::util::{check_history, new_empty_user_model};
use crate::types::{
    AutoFilter, CustomFilter, DateGroup, DateGrouping, DynamicFilterKind, FilterCriteria,
    FilterOperator,
};
use crate::{ReferenceChange, UserModel, MAX_FILTER_VALUES};

/// Header in row 1, ten rows of data in rows 2 to 11:
/// A: city, B: amount, C: date (2022-11-01 .. 2022-11-10 shifted)
const DATA: [(&str, &str, &str); 10] = [
    ("Berlin", "10", "2022-11-08"),
    ("Hamburg", "25", "2022-11-09"),
    ("berlin", "30", "2022-11-07"),
    ("München", "5", "2022-10-31"),
    ("Bern", "", "2022-12-01"),
    ("Köln", "50", "2021-11-08"),
    ("Berlin", "10", "2022-11-12"),
    ("Hannover", "40", "2022-11-13"),
    ("Ulm", "20", "2022-03-15"),
    ("Essen", "15", "2022-11-06"),
];

fn ledger(model: &mut UserModel) {
    for (c, h) in ["Stadt", "Betrag", "Datum"].iter().enumerate() {
        model.set_user_input(0, 1, c as i32 + 1, h).unwrap();
    }
    for (i, (a, b, c)) in DATA.iter().enumerate() {
        let r = i as i32 + 2;
        model.set_user_input(0, r, 1, a).unwrap();
        if !b.is_empty() {
            model.set_user_input(0, r, 2, b).unwrap();
        }
        model.set_user_input(0, r, 3, c).unwrap();
    }
}

fn filtered<'a>() -> UserModel<'a> {
    let mut model = new_empty_user_model();
    mock_time::set_mock_time(1667906008578);
    ledger(&mut model);
    model
        .set_auto_filter(
            0,
            &Area {
                sheet: 0,
                row: 1,
                column: 1,
                width: 3,
                height: 11,
            },
        )
        .unwrap();
    model
}

/// The rows (2 to 11) that are shown
fn shown(model: &UserModel) -> Vec<i32> {
    (2..=11)
        .filter(|r| !model.model.is_row_hidden(0, *r).unwrap())
        .collect()
}

fn values(list: &[&str], blank: bool) -> FilterCriteria {
    FilterCriteria::Values {
        values: list.iter().map(|s| s.to_string()).collect(),
        blank,
        date_groups: vec![],
    }
}

fn condition(operator: FilterOperator, value: &str) -> CustomFilter {
    CustomFilter {
        operator,
        value: value.to_string(),
    }
}

fn custom(operator: FilterOperator, value: &str) -> FilterCriteria {
    FilterCriteria::Custom {
        first: condition(operator, value),
        second: None,
    }
}

#[test]
fn values_ignore_case_and_blank() {
    let mut model = filtered();
    model
        .set_filter(0, 1, values(&["Berlin", "Köln"], false))
        .unwrap();
    // berlin and Berlin are the same entry
    assert_eq!(shown(&model), [2, 4, 7, 8]);
    model.set_filter(0, 2, values(&["10", "30"], true)).unwrap();
    // Two columns together: city in the list AND amount 10 or 30 or empty
    assert_eq!(shown(&model), [2, 4, 8]);
    let filter = model.get_auto_filter(0).unwrap().unwrap();
    assert_eq!(filter.reference, "A1:C11");
    assert_eq!(filter.columns.len(), 2);
}

#[test]
fn values_by_displayed_text() {
    let mut model = filtered();
    model
        .update_range_style(
            &Area {
                sheet: 0,
                row: 2,
                column: 2,
                width: 1,
                height: 10,
            },
            "num_fmt",
            "0.00",
        )
        .unwrap();
    model.set_filter(0, 2, values(&["10.00"], false)).unwrap();
    assert_eq!(shown(&model), [2, 8]);
}

#[test]
fn custom_text_conditions() {
    let mut model = filtered();
    // begins with "Ber"
    model
        .set_filter(0, 1, custom(FilterOperator::Equal, "Ber*"))
        .unwrap();
    assert_eq!(shown(&model), [2, 4, 6, 8]);
    // contains "l"
    model
        .set_filter(0, 1, custom(FilterOperator::Equal, "*l*"))
        .unwrap();
    assert_eq!(shown(&model), [2, 4, 7, 8, 10]);
    // does not contain "e"
    model
        .set_filter(0, 1, custom(FilterOperator::NotEqual, "*e*"))
        .unwrap();
    assert_eq!(shown(&model), [3, 7, 10]);
    // ends with "n", one character wildcard
    model
        .set_filter(0, 1, custom(FilterOperator::Equal, "?er?"))
        .unwrap();
    assert_eq!(shown(&model), [6]);
    // equal, any case
    model
        .set_filter(0, 1, custom(FilterOperator::Equal, "BERLIN"))
        .unwrap();
    assert_eq!(shown(&model), [2, 4, 8]);
}

#[test]
fn custom_number_conditions_and_or() {
    let mut model = filtered();
    model
        .set_filter(0, 2, custom(FilterOperator::GreaterThan, "20"))
        .unwrap();
    assert_eq!(shown(&model), [3, 4, 7, 9]);
    model
        .set_filter(0, 2, custom(FilterOperator::GreaterThanOrEqual, "20"))
        .unwrap();
    assert_eq!(shown(&model), [3, 4, 7, 9, 10]);
    // between 10 and 25 (AND)
    model
        .set_filter(
            0,
            2,
            FilterCriteria::Custom {
                first: condition(FilterOperator::GreaterThanOrEqual, "10"),
                second: Some((true, condition(FilterOperator::LessThanOrEqual, "25"))),
            },
        )
        .unwrap();
    assert_eq!(shown(&model), [2, 3, 8, 10, 11]);
    // below 10 or above 40 (OR)
    model
        .set_filter(
            0,
            2,
            FilterCriteria::Custom {
                first: condition(FilterOperator::LessThan, "10"),
                second: Some((false, condition(FilterOperator::GreaterThan, "40"))),
            },
        )
        .unwrap();
    assert_eq!(shown(&model), [5, 7]);
    // not equal: the empty cell stays
    model
        .set_filter(0, 2, custom(FilterOperator::NotEqual, "10"))
        .unwrap();
    assert_eq!(shown(&model), [3, 4, 5, 6, 7, 9, 10, 11]);
    // equal to nothing: only the empty cell
    model
        .set_filter(0, 2, custom(FilterOperator::Equal, ""))
        .unwrap();
    assert_eq!(shown(&model), [6]);
    // a number is smaller than any text, and an empty cell is neither
    model
        .set_filter(0, 2, custom(FilterOperator::GreaterThan, "abc"))
        .unwrap();
    assert_eq!(shown(&model), Vec::<i32>::new());
    model
        .set_filter(0, 2, custom(FilterOperator::LessThan, "abc"))
        .unwrap();
    assert_eq!(shown(&model), [2, 3, 4, 5, 7, 8, 9, 10, 11]);
    // and text is bigger than any number
    model.clear_filter(0, None).unwrap();
    model
        .set_filter(0, 1, custom(FilterOperator::GreaterThan, "5"))
        .unwrap();
    assert_eq!(shown(&model), (2..=11).collect::<Vec<_>>());
}

#[test]
fn top_and_bottom() {
    let mut model = filtered();
    let top = |top: bool, percent: bool, value: f64| FilterCriteria::Top10 {
        top,
        percent,
        value,
    };
    model.set_filter(0, 2, top(true, false, 3.0)).unwrap();
    // 50, 40, 30
    assert_eq!(shown(&model), [4, 7, 9]);
    model.set_filter(0, 2, top(false, false, 2.0)).unwrap();
    // 5, 10 and the other 10 passes too
    assert_eq!(shown(&model), [2, 5, 8]);
    // 20 percent of the 9 numbers is one
    model.set_filter(0, 2, top(true, true, 20.0)).unwrap();
    assert_eq!(shown(&model), [7]);
    assert!(model.set_filter(0, 2, top(true, false, 0.0)).is_err());
}

#[test]
fn above_and_below_average() {
    let mut model = filtered();
    let avg = |kind| FilterCriteria::Dynamic {
        kind,
        value: None,
        max_value: None,
    };
    // 10 25 30 5 50 10 40 20 15: the average is 205 / 9 = 22.8
    model
        .set_filter(0, 2, avg(DynamicFilterKind::AboveAverage))
        .unwrap();
    assert_eq!(shown(&model), [3, 4, 7, 9]);
    model
        .set_filter(0, 2, avg(DynamicFilterKind::BelowAverage))
        .unwrap();
    assert_eq!(shown(&model), [2, 5, 8, 10, 11]);
}

#[test]
fn dynamic_dates() {
    // Today is Tuesday the 8th of November 2022 (UTC)
    let mut model = filtered();
    let dynamic = |kind| FilterCriteria::Dynamic {
        kind,
        value: None,
        max_value: None,
    };
    use DynamicFilterKind::*;
    let kinds = [
        Today,
        Tomorrow,
        Yesterday,
        ThisWeek,
        NextWeek,
        LastWeek,
        ThisMonth,
        LastMonth,
        NextMonth,
        ThisQuarter,
        ThisYear,
        LastYear,
        YearToDate,
        Quarter(1),
        Month(11),
    ];
    for kind in kinds {
        model.set_filter(0, 3, dynamic(kind)).unwrap();
        let got = shown(&model);
        let want = expected_rows(kind);
        assert_eq!(got, want, "{kind:?}");
    }
}

/// The rows of DATA that fall in the period, worked out by hand for the 8th of November 2022
fn expected_rows(kind: DynamicFilterKind) -> Vec<i32> {
    use DynamicFilterKind::*;
    // Dates by row: 2: 11-08, 3: 11-09, 4: 11-07, 5: 10-31, 6: 12-01, 7: 2021-11-08,
    // 8: 11-12, 9: 11-13, 10: 03-15, 11: 11-06
    match kind {
        Today => vec![2],
        Tomorrow => vec![3],
        Yesterday => vec![4],
        ThisWeek => vec![2, 3, 4, 8, 11],
        NextWeek => vec![9],
        LastWeek => vec![5],
        ThisMonth => vec![2, 3, 4, 8, 9, 11],
        LastMonth => vec![5],
        NextMonth => vec![6],
        ThisQuarter => vec![2, 3, 4, 5, 6, 8, 9, 11],
        ThisYear => vec![2, 3, 4, 5, 6, 8, 9, 10, 11],
        LastYear => vec![7],
        YearToDate => vec![2, 4, 5, 10, 11],
        Quarter(1) => vec![10],
        Month(11) => vec![2, 3, 4, 7, 8, 9, 11],
        _ => vec![],
    }
}

#[test]
fn date_groups_in_a_values_filter() {
    let mut model = filtered();
    let group = |year, month, day, grouping| DateGroup {
        year,
        month,
        day,
        hour: None,
        minute: None,
        second: None,
        grouping,
    };
    model
        .set_filter(
            0,
            3,
            FilterCriteria::Values {
                values: vec![],
                blank: false,
                date_groups: vec![
                    group(2022, Some(11), Some(8), DateGrouping::Day),
                    group(2021, None, None, DateGrouping::Year),
                ],
            },
        )
        .unwrap();
    assert_eq!(shown(&model), [2, 7]);
    model
        .set_filter(
            0,
            3,
            FilterCriteria::Values {
                values: vec![],
                blank: false,
                date_groups: vec![group(2022, Some(10), None, DateGrouping::Month)],
            },
        )
        .unwrap();
    assert_eq!(shown(&model), [5]);
}

#[test]
fn a_color_filter_is_kept_and_does_not_hide() {
    let mut model = filtered();
    model
        .set_filter(
            0,
            1,
            FilterCriteria::Color {
                cell_color: true,
                dxf_id: Some(0),
            },
        )
        .unwrap();
    assert_eq!(shown(&model), (2..=11).collect::<Vec<_>>());
}

#[test]
fn a_row_hidden_by_hand_is_shown_by_the_filter() {
    let mut model = filtered();
    model.set_rows_hidden(0, 3, 4, true).unwrap();
    model
        .set_filter(0, 1, custom(FilterOperator::Equal, "*"))
        .unwrap();
    assert_eq!(shown(&model), (2..=11).collect::<Vec<_>>());
    // Rows outside the filter stay as they are
    model.set_rows_hidden(0, 20, 21, true).unwrap();
    model.reapply_filter(0).unwrap();
    assert!(model.model.is_row_hidden(0, 20).unwrap());
}

#[test]
fn editing_does_not_refilter_but_reapply_does() {
    let mut model = filtered();
    model.set_filter(0, 1, values(&["Berlin"], false)).unwrap();
    assert_eq!(shown(&model), [2, 4, 8]);
    model.set_user_input(0, 5, 1, "Berlin").unwrap();
    // The row of "München" is still hidden, and the row of Berlin that was changed stays
    assert_eq!(shown(&model), [2, 4, 8]);
    model.set_user_input(0, 2, 1, "Rom").unwrap();
    assert_eq!(shown(&model), [2, 4, 8]);
    model.reapply_filter(0).unwrap();
    assert_eq!(shown(&model), [4, 5, 8]);
    model.undo().unwrap();
    assert_eq!(shown(&model), [2, 4, 8]);
}

#[test]
fn clear_one_column_or_all() {
    let mut model = filtered();
    model.set_filter(0, 1, values(&["Berlin"], false)).unwrap();
    model
        .set_filter(0, 2, custom(FilterOperator::GreaterThan, "10"))
        .unwrap();
    assert_eq!(shown(&model), [4]);
    model.clear_filter(0, Some(2)).unwrap();
    assert_eq!(shown(&model), [2, 4, 8]);
    assert_eq!(model.get_auto_filter(0).unwrap().unwrap().columns.len(), 1);
    model.clear_filter(0, None).unwrap();
    assert_eq!(shown(&model), (2..=11).collect::<Vec<_>>());
    assert!(model
        .get_auto_filter(0)
        .unwrap()
        .unwrap()
        .columns
        .is_empty());
    // the filter is still on
    assert!(model.clear_filter(0, Some(9)).is_err());
}

#[test]
fn switching_the_filter_on_and_off() {
    let mut model = filtered();
    model.set_filter(0, 1, values(&["Berlin"], false)).unwrap();
    model.remove_auto_filter(0).unwrap();
    assert_eq!(shown(&model), (2..=11).collect::<Vec<_>>());
    assert!(model.get_auto_filter(0).unwrap().is_none());
    assert!(model.set_filter(0, 1, values(&["x"], false)).is_err());
    assert!(model.reapply_filter(0).is_err());
    model.undo().unwrap();
    assert_eq!(shown(&model), [2, 4, 8]);
    assert!(model.get_auto_filter(0).unwrap().is_some());
    // A range of a single row is not a filter
    let area = Area {
        sheet: 0,
        row: 1,
        column: 1,
        width: 3,
        height: 1,
    };
    assert!(model.set_auto_filter(0, &area).is_err());
}

#[test]
fn filter_values_are_counted_and_ordered() {
    let mut model = new_empty_user_model();
    for (i, v) in ["b", "10", "a", "B", "2", "", "TRUE", "10", "=1/0"]
        .iter()
        .enumerate()
    {
        if !v.is_empty() {
            model.set_user_input(0, i as i32 + 2, 1, v).unwrap();
        }
        model
            .set_user_input(0, i as i32 + 2, 2, &(i % 3).to_string())
            .unwrap();
    }
    model.set_user_input(0, 1, 1, "H").unwrap();
    model.set_user_input(0, 1, 2, "G").unwrap();
    model
        .set_auto_filter(
            0,
            &Area {
                sheet: 0,
                row: 1,
                column: 1,
                width: 2,
                height: 10,
            },
        )
        .unwrap();
    let list = model.filter_values(0, 1).unwrap();
    let texts: Vec<(&str, u32)> = list
        .values
        .iter()
        .map(|v| (v.text.as_str(), v.count))
        .collect();
    // Numbers, text (b and B are one), TRUE, errors
    assert_eq!(
        texts,
        [
            ("2", 1),
            ("10", 2),
            ("a", 1),
            ("b", 2),
            ("TRUE", 1),
            ("#DIV/0!", 1)
        ]
    );
    assert_eq!(list.blanks, 1);
    assert!(!list.truncated);

    // The list leaves out the rows that the other columns hide, not this one's own
    model.set_filter(0, 2, values(&["0"], false)).unwrap();
    let list = model.filter_values(0, 1).unwrap();
    let texts: Vec<&str> = list.values.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(texts, ["b", "TRUE"]);
    model.set_filter(0, 1, values(&["a"], false)).unwrap();
    let list = model.filter_values(0, 1).unwrap();
    assert_eq!(list.values.len(), 2);
    assert!(model.filter_values(0, 7).is_err());
}

#[test]
fn filter_values_stop_at_ten_thousand() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "H").unwrap();
    for i in 0..(MAX_FILTER_VALUES as i32 + 5) {
        model
            .set_user_input(0, i + 2, 1, &format!("v{i:05}"))
            .unwrap();
    }
    model
        .set_auto_filter(
            0,
            &Area {
                sheet: 0,
                row: 1,
                column: 1,
                width: 1,
                height: MAX_FILTER_VALUES as i32 + 6,
            },
        )
        .unwrap();
    let list = model.filter_values(0, 1).unwrap();
    assert_eq!(list.values.len(), MAX_FILTER_VALUES);
    assert!(list.truncated);
}

#[test]
fn subtotal_skips_the_filtered_rows() {
    let mut model = filtered();
    model
        .set_user_input(0, 13, 2, "=SUBTOTAL(9,B2:B11)")
        .unwrap();
    model
        .set_user_input(0, 14, 2, "=SUBTOTAL(109,B2:B11)")
        .unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 13, 2).unwrap(), "205");
    model.set_filter(0, 1, values(&["Berlin"], false)).unwrap();
    // 10 + 30 + 10
    assert_eq!(model.get_formatted_cell_value(0, 13, 2).unwrap(), "50");
    assert_eq!(model.get_formatted_cell_value(0, 14, 2).unwrap(), "50");
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 13, 2).unwrap(), "205");
}

fn probe(model: &UserModel) -> (Vec<i32>, Option<AutoFilter>) {
    (shown(model), model.get_auto_filter(0).unwrap())
}

#[test]
fn undo_redo_and_external_diffs() {
    let setup = |m: &mut UserModel| {
        ledger(m);
        m.set_auto_filter(
            0,
            &Area {
                sheet: 0,
                row: 1,
                column: 1,
                width: 3,
                height: 11,
            },
        )
        .unwrap();
        m.set_rows_hidden(0, 9, 9, true).unwrap();
    };
    check_history(
        setup,
        |m| {
            m.set_filter(0, 1, values(&["Berlin", "Köln"], false))
                .unwrap()
        },
        probe,
    );
    check_history(
        |m| {
            setup(m);
            m.set_filter(0, 1, values(&["Berlin"], false)).unwrap();
        },
        |m| {
            m.set_filter(0, 2, custom(FilterOperator::GreaterThan, "5"))
                .unwrap()
        },
        probe,
    );
    check_history(
        |m| {
            setup(m);
            m.set_filter(0, 1, values(&["Berlin"], false)).unwrap();
        },
        |m| m.clear_filter(0, None).unwrap(),
        probe,
    );
    check_history(
        |m| {
            setup(m);
            m.set_filter(0, 1, values(&["Berlin"], false)).unwrap();
        },
        |m| m.remove_auto_filter(0).unwrap(),
        probe,
    );
    check_history(
        |m| {
            setup(m);
            m.set_filter(0, 1, values(&["Berlin"], false)).unwrap();
            m.set_user_input(0, 5, 1, "Berlin").unwrap();
        },
        |m| m.reapply_filter(0).unwrap(),
        probe,
    );
}

#[test]
fn a_filter_is_one_step_of_two_diffs() {
    let mut model = filtered();
    model.flush_send_queue();
    model.set_filter(0, 1, values(&["Berlin"], false)).unwrap();
    let queue: Vec<crate::user_model::history::QueueDiffs> =
        bitcode::decode(&model.flush_send_queue()).unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].list.len(), 2);
}

#[test]
fn the_filter_follows_rows_and_columns() {
    let mut model = filtered();
    model
        .set_filter(0, 2, custom(FilterOperator::GreaterThan, "10"))
        .unwrap();
    let filter = |m: &UserModel| m.get_auto_filter(0).unwrap().unwrap();

    model.insert_rows(0, 5, 2).unwrap();
    assert_eq!(filter(&model).reference, "A1:C13");
    model.undo().unwrap();
    assert_eq!(filter(&model).reference, "A1:C11");

    // Deleting the first data row, then the last
    model.delete_rows(0, 2, 1).unwrap();
    assert_eq!(filter(&model).reference, "A1:C10");
    model.undo().unwrap();
    assert_eq!(filter(&model).reference, "A1:C11");
    model.delete_rows(0, 11, 1).unwrap();
    assert_eq!(filter(&model).reference, "A1:C10");
    model.undo().unwrap();
    assert_eq!(filter(&model).reference, "A1:C11");
    // Rows above it move it down; the header row too
    model.insert_rows(0, 1, 1).unwrap();
    assert_eq!(filter(&model).reference, "A2:C12");
    model.undo().unwrap();

    // The condition moves with its column
    model.insert_columns(0, 2, 1).unwrap();
    let f = filter(&model);
    assert_eq!(f.reference, "A1:D11");
    assert_eq!(f.columns[0].column_id, 2);
    model.undo().unwrap();
    model.delete_columns(0, 1, 1).unwrap();
    let f = filter(&model);
    assert_eq!(f.reference, "A1:B11");
    assert_eq!(f.columns[0].column_id, 0);
    model.undo().unwrap();
    // Deleting the column that has the condition drops it
    model.delete_columns(0, 2, 1).unwrap();
    assert!(filter(&model).columns.is_empty());
    model.undo().unwrap();
    assert_eq!(filter(&model).columns.len(), 1);
    // All of the range deleted: the filter is gone, and undo brings it back
    model.delete_rows(0, 1, 11).unwrap();
    assert!(model.get_auto_filter(0).unwrap().is_none());
    model.undo().unwrap();
    assert_eq!(filter(&model).columns.len(), 1);
    let _ = ReferenceChange::InsertRows {
        sheet: 0,
        row: 1,
        count: 1,
    };
}

#[test]
fn the_filter_following_rows_replays_through_the_queue() {
    check_history(
        |m| {
            ledger(m);
            m.set_auto_filter(
                0,
                &Area {
                    sheet: 0,
                    row: 1,
                    column: 1,
                    width: 3,
                    height: 11,
                },
            )
            .unwrap();
            m.set_filter(0, 2, custom(FilterOperator::GreaterThan, "10"))
                .unwrap();
        },
        |m| m.delete_rows(0, 2, 2).unwrap(),
        |m| m.get_auto_filter(0).unwrap(),
    );
    check_history(
        |m| {
            ledger(m);
            m.set_auto_filter(
                0,
                &Area {
                    sheet: 0,
                    row: 1,
                    column: 1,
                    width: 3,
                    height: 11,
                },
            )
            .unwrap();
            m.set_filter(0, 2, custom(FilterOperator::GreaterThan, "10"))
                .unwrap();
        },
        |m| m.insert_columns(0, 1, 2).unwrap(),
        |m| m.get_auto_filter(0).unwrap(),
    );
}
