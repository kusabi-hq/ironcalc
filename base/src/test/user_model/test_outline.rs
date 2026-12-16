#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;
use crate::UserModel;

fn model() -> UserModel<'static> {
    UserModel::from_model(new_empty_model())
}

fn levels(m: &UserModel, rows: std::ops::RangeInclusive<i32>) -> Vec<u8> {
    rows.map(|r| m.get_row_outline_level(0, r).unwrap())
        .collect()
}

fn hidden(m: &UserModel, rows: std::ops::RangeInclusive<i32>) -> Vec<bool> {
    rows.map(|r| m.model.is_row_hidden(0, r).unwrap()).collect()
}

#[test]
fn group_ungroup_rows_with_undo() {
    let mut m = model();
    m.group_rows(0, 2, 4).unwrap();
    assert_eq!(levels(&m, 1..=5), vec![0, 1, 1, 1, 0]);
    m.group_rows(0, 3, 3).unwrap();
    assert_eq!(levels(&m, 1..=5), vec![0, 1, 2, 1, 0]);
    assert_eq!(m.get_max_outline_levels(0).unwrap(), (2, 0));
    m.ungroup_rows(0, 2, 4).unwrap();
    assert_eq!(levels(&m, 1..=5), vec![0, 0, 1, 0, 0]);
    m.undo().unwrap();
    assert_eq!(levels(&m, 1..=5), vec![0, 1, 2, 1, 0]);
    m.undo().unwrap();
    m.undo().unwrap();
    assert_eq!(levels(&m, 1..=5), vec![0; 5]);
    m.redo().unwrap();
    m.redo().unwrap();
    assert_eq!(levels(&m, 1..=5), vec![0, 1, 2, 1, 0]);
}

#[test]
fn eight_levels_at_most() {
    let mut m = model();
    // Eight levels are seven groups: the ungrouped rows are the first level
    for _ in 0..7 {
        m.group_rows(0, 1, 2).unwrap();
    }
    assert_eq!(m.get_row_outline_level(0, 1).unwrap(), 7);
    assert!(m.group_rows(0, 1, 2).is_err());
    assert!(m.group_columns(0, 0, 2).is_err());
    for _ in 0..7 {
        m.group_columns(0, 2, 3).unwrap();
    }
    assert!(m.group_columns(0, 2, 3).is_err());
    assert_eq!(m.get_max_outline_levels(0).unwrap(), (7, 7));
}

#[test]
fn collapse_and_expand_rows_nested() {
    let mut m = model();
    // outer group 2..=8, inner group 4..=5, summary row below: 9 and 6
    m.group_rows(0, 2, 8).unwrap();
    m.group_rows(0, 4, 5).unwrap();
    // Collapse the inner group: its summary row is 6
    m.collapse_rows(0, 6).unwrap();
    assert_eq!(
        hidden(&m, 1..=9),
        vec![false, false, false, true, true, false, false, false, false]
    );
    assert!(m.is_row_collapsed(0, 6).unwrap());
    // Collapse the outer group: all of 2..=8 hide
    m.collapse_rows(0, 9).unwrap();
    assert_eq!(
        hidden(&m, 1..=9),
        vec![false, true, true, true, true, true, true, true, false]
    );
    // Expand the outer one: the inner stays collapsed
    m.expand_rows(0, 9).unwrap();
    assert_eq!(
        hidden(&m, 1..=9),
        vec![false, false, false, true, true, false, false, false, false]
    );
    assert!(!m.is_row_collapsed(0, 9).unwrap());
    assert!(m.is_row_collapsed(0, 6).unwrap());
    m.expand_rows(0, 6).unwrap();
    assert_eq!(hidden(&m, 1..=9), vec![false; 9]);
    // No group above row 1
    assert!(m.collapse_rows(0, 1).is_err());
    // Undo, redo
    m.undo().unwrap();
    assert_eq!(
        hidden(&m, 1..=9),
        vec![false, false, false, true, true, false, false, false, false]
    );
    m.undo().unwrap();
    m.undo().unwrap();
    m.undo().unwrap();
    assert_eq!(hidden(&m, 1..=9), vec![false; 9]);
    assert!(!m.is_row_collapsed(0, 6).unwrap());
    m.redo().unwrap();
    m.redo().unwrap();
    assert!(m.is_row_collapsed(0, 9).unwrap());
}

#[test]
fn summary_above_and_columns() {
    let mut m = model();
    m.set_outline_summary(0, false, false).unwrap();
    assert_eq!(m.get_outline_summary(0).unwrap(), (false, false));
    m.group_rows(0, 3, 5).unwrap();
    // summary row above: row 2
    m.collapse_rows(0, 2).unwrap();
    assert_eq!(
        hidden(&m, 1..=6),
        vec![false, false, true, true, true, false]
    );
    m.expand_rows(0, 2).unwrap();
    m.group_columns(0, 4, 6).unwrap();
    m.collapse_columns(0, 3).unwrap();
    assert!(m.model.is_column_hidden(0, 5).unwrap());
    assert!(m.is_column_collapsed(0, 3).unwrap());
    m.undo().unwrap();
    assert!(!m.model.is_column_hidden(0, 5).unwrap());
    m.undo().unwrap();
    assert_eq!(m.get_column_outline_level(0, 5).unwrap(), 0);
    m.undo().unwrap();
    m.undo().unwrap();
    m.undo().unwrap();
    m.undo().unwrap();
    assert_eq!(m.get_outline_summary(0).unwrap(), (true, true));
}

#[test]
fn ungroup_a_collapsed_group_shows_rows() {
    let mut m = model();
    m.group_rows(0, 2, 4).unwrap();
    m.collapse_rows(0, 5).unwrap();
    m.ungroup_rows(0, 2, 4).unwrap();
    assert_eq!(hidden(&m, 1..=5), vec![false; 5]);
    assert!(!m.is_row_collapsed(0, 5).unwrap());
    m.undo().unwrap();
    assert_eq!(hidden(&m, 1..=5), vec![false, true, true, true, false]);
    assert!(m.is_row_collapsed(0, 5).unwrap());
}

#[test]
fn level_buttons() {
    let mut m = model();
    m.group_rows(0, 2, 8).unwrap();
    m.group_rows(0, 4, 5).unwrap();
    m.show_row_outline_level(0, 1).unwrap();
    assert_eq!(
        hidden(&m, 1..=9),
        vec![false, true, true, true, true, true, true, true, false]
    );
    assert!(m.is_row_collapsed(0, 9).unwrap());
    m.show_row_outline_level(0, 2).unwrap();
    assert_eq!(
        hidden(&m, 1..=9),
        vec![false, false, false, true, true, false, false, false, false]
    );
    assert!(!m.is_row_collapsed(0, 9).unwrap());
    assert!(m.is_row_collapsed(0, 6).unwrap());
    m.show_row_outline_level(0, 3).unwrap();
    assert_eq!(hidden(&m, 1..=9), vec![false; 9]);
    assert!(m.show_row_outline_level(0, 0).is_err());
}

#[test]
fn columns_keep_their_widths() {
    let mut m = model();
    m.set_columns_width(0, 3, 3, 120.0).unwrap();
    m.group_columns(0, 2, 4).unwrap();
    assert_eq!(m.get_column_width(0, 3).unwrap(), 120.0);
    m.ungroup_columns(0, 2, 4).unwrap();
    assert_eq!(m.get_column_width(0, 3).unwrap(), 120.0);
    assert_eq!(m.get_column_outline_level(0, 3).unwrap(), 0);
}

#[test]
fn rows_move_with_insert_and_delete() {
    let mut m = model();
    m.group_rows(0, 5, 6).unwrap();
    m.insert_rows(0, 2, 1).unwrap();
    assert_eq!(levels(&m, 5..=8), vec![0, 1, 1, 0]);
    m.delete_rows(0, 1, 1).unwrap();
    assert_eq!(levels(&m, 4..=7), vec![0, 1, 1, 0]);
}

#[test]
fn diffs_travel_to_another_model() {
    let mut m = model();
    let mut remote = model();
    m.group_rows(0, 2, 4).unwrap();
    m.set_outline_summary(0, false, true).unwrap();
    m.collapse_rows(0, 1).unwrap();
    m.group_columns(0, 2, 3).unwrap();
    let step = m.flush_send_queue();
    remote.apply_external_diffs(&step).unwrap();
    assert_eq!(levels(&remote, 1..=5), vec![0, 1, 1, 1, 0]);
    assert_eq!(hidden(&remote, 1..=5), hidden(&m, 1..=5));
    assert_eq!(remote.get_outline_summary(0).unwrap(), (false, true));
    assert_eq!(remote.get_column_outline_level(0, 3).unwrap(), 1);
    assert!(remote.is_row_collapsed(0, 1).unwrap());
    m.undo().unwrap();
    m.undo().unwrap();
    m.undo().unwrap();
    m.undo().unwrap();
    let undo = m.flush_send_queue();
    remote.apply_external_diffs(&undo).unwrap();
    assert_eq!(levels(&remote, 1..=5), vec![0; 5]);
    assert_eq!(hidden(&remote, 1..=5), vec![false; 5]);
    m.redo().unwrap();
    m.redo().unwrap();
    m.redo().unwrap();
    m.redo().unwrap();
    let redo = m.flush_send_queue();
    remote.apply_external_diffs(&redo).unwrap();
    assert_eq!(hidden(&remote, 1..=5), hidden(&m, 1..=5));
    remote.undo_external_diffs(&redo).unwrap();
    assert_eq!(levels(&remote, 1..=5), vec![0; 5]);
    remote.undo_external_diffs(&step).unwrap();
    assert_eq!(remote.get_outline_summary(0).unwrap(), (true, true));
}

#[test]
fn a_large_group_is_a_few_runs() {
    let mut m = model();
    m.group_rows(0, 1, 100_000).unwrap();
    m.collapse_rows(0, 100_001).unwrap();
    let q = m.flush_send_queue();
    assert!(q.len() < 1024, "{}", q.len());
    assert!(m.model.is_row_hidden(0, 77_777).unwrap());
}
