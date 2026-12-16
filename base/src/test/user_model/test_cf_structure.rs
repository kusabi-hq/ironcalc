#![allow(clippy::unwrap_used)]

use crate::{
    cf_types::{CfRuleInput, Cfvo, ColorScaleThreshold},
    test::user_model::util::new_empty_user_model,
    types::Color,
    UserModel,
};

fn scale() -> CfRuleInput {
    CfRuleInput::ColorScale {
        thresholds: vec![
            ColorScaleThreshold {
                cfvo: Cfvo::Min,
                color: Color::Rgb("#FF0000".to_string()),
            },
            ColorScaleThreshold {
                cfvo: Cfvo::Max,
                color: Color::Rgb("#00FF00".to_string()),
            },
        ],
    }
}

fn ranges(m: &UserModel) -> Vec<String> {
    m.get_conditional_formatting_list(0)
        .unwrap()
        .into_iter()
        .map(|v| v.range)
        .collect()
}

fn with_rule(range: &str) -> UserModel<'static> {
    let mut m = new_empty_user_model();
    m.add_conditional_formatting(0, range, scale()).unwrap();
    m
}

/// Runs `action`, and checks it, its undo and its redo, in this model and in one that gets
/// the queued diffs
fn check(
    range: &str,
    action: impl Fn(&mut UserModel),
    after: &[&str],
) {
    let mut m = with_rule(range);
    let mut remote = new_empty_user_model();
    let setup = m.flush_send_queue();
    remote.apply_external_diffs(&setup).unwrap();
    assert_eq!(ranges(&remote), ranges(&m));
    let original = ranges(&m);
    action(&mut m);
    assert_eq!(ranges(&m), after, "after");
    let step = m.flush_send_queue();
    m.undo().unwrap();
    assert_eq!(ranges(&m), original, "undo");
    let undo = m.flush_send_queue();
    m.redo().unwrap();
    assert_eq!(ranges(&m), after, "redo");
    let redo = m.flush_send_queue();

    remote.apply_external_diffs(&step).unwrap();
    assert_eq!(ranges(&remote), after, "remote");
    remote.apply_external_diffs(&undo).unwrap();
    assert_eq!(ranges(&remote), original, "remote undo");
    remote.apply_external_diffs(&redo).unwrap();
    assert_eq!(ranges(&remote), after, "remote redo");
    remote.undo_external_diffs(&redo).unwrap();
    assert_eq!(ranges(&remote), original, "remote reverted");
}

#[test]
fn insert_rows_shift_and_grow() {
    // Before the range: it moves
    check("A5:A10", |m| m.insert_rows(0, 2, 3).unwrap(), &["A8:A13"]);
    // Inside: it grows
    check("A5:A10", |m| m.insert_rows(0, 7, 2).unwrap(), &["A5:A12"]);
    // At its first row: the cells move down with it
    check("A5:A10", |m| m.insert_rows(0, 5, 1).unwrap(), &["A6:A11"]);
    // After: nothing
    check("A5:A10", |m| m.insert_rows(0, 11, 4).unwrap(), &["A5:A10"]);
}

#[test]
fn delete_rows_shrink_and_remove() {
    // A middle row: the range is one row shorter
    check("A1:A10", |m| m.delete_rows(0, 5, 1).unwrap(), &["A1:A9"]);
    // The first and the last rows
    check("A1:A10", |m| m.delete_rows(0, 1, 1).unwrap(), &["A1:A9"]);
    check("A1:A10", |m| m.delete_rows(0, 10, 1).unwrap(), &["A1:A9"]);
    // A span that covers an end
    check("A3:A10", |m| m.delete_rows(0, 1, 5).unwrap(), &["A1:A5"]);
    check("A3:A10", |m| m.delete_rows(0, 8, 5).unwrap(), &["A3:A7"]);
    // Above: it moves up
    check("A5:A10", |m| m.delete_rows(0, 1, 2).unwrap(), &["A3:A8"]);
    // All of it: the rule is gone
    check("A3:A5", |m| m.delete_rows(0, 2, 5).unwrap(), &[]);
    check("A3", |m| m.delete_rows(0, 3, 1).unwrap(), &[]);
}

#[test]
fn delete_columns_and_several_areas() {
    check("B2:D4", |m| m.delete_columns(0, 3, 1).unwrap(), &["B2:C4"]);
    check("B2:D4", |m| m.delete_columns(0, 2, 3).unwrap(), &[]);
    check("B2:D4", |m| m.insert_columns(0, 3, 2).unwrap(), &["B2:F4"]);
    // The area that is gone leaves the other
    check(
        "A1:A3 C5:C9",
        |m| m.delete_rows(0, 1, 3).unwrap(),
        &["C2:C6"],
    );
    check(
        "A1:A3 C5:C9",
        |m| m.delete_rows(0, 5, 2).unwrap(),
        &["A1:A3 C5:C7"],
    );
}

#[test]
fn move_rows_carries_the_range() {
    check(
        "A1:A3",
        |m| m.move_rows_action(0, 1, 1, 5).unwrap(),
        // The first row goes below the 5th: the others come up by one
        &["A1:A2 A6"],
    );
}

#[test]
fn deleted_rule_comes_back_with_its_cells_and_priority() {
    let mut m = new_empty_user_model();
    m.add_conditional_formatting(0, "A1:A3", scale()).unwrap();
    m.add_conditional_formatting(0, "C1:C3", scale()).unwrap();
    let before = m.get_conditional_formatting_list(0).unwrap();
    m.delete_rows(0, 1, 3).unwrap();
    assert!(ranges(&m).is_empty());
    m.undo().unwrap();
    let after = m.get_conditional_formatting_list(0).unwrap();
    assert_eq!(before.len(), after.len());
    for (a, b) in before.iter().zip(&after) {
        assert_eq!((&a.range, a.priority), (&b.range, b.priority));
    }
}

#[test]
fn cut_across_a_range_splits_it() {
    let mut m = with_rule("A1:A10");
    // Cut A4:A6 and paste at C1
    m.set_selected_cell(4, 1).unwrap();
    m.set_selected_range(4, 1, 6, 1).unwrap();
    let cp = m.copy_to_clipboard().unwrap();
    m.set_selected_cell(11, 6).unwrap();
    m.paste_from_clipboard(0, (4, 1, 6, 1), &cp.data, true)
        .unwrap();
    assert_eq!(ranges(&m), vec!["A1:A3 A7:A10 F11:F13"]);
    m.undo().unwrap();
    assert_eq!(ranges(&m), vec!["A1:A10"]);
    m.redo().unwrap();
    assert_eq!(ranges(&m), vec!["A1:A3 A7:A10 F11:F13"]);
}

#[test]
fn copy_paste_makes_a_rule_for_the_copy() {
    let mut m = with_rule("A1:A10");
    m.set_selected_cell(4, 1).unwrap();
    m.set_selected_range(4, 1, 6, 1).unwrap();
    let cp = m.copy_to_clipboard().unwrap();
    m.set_selected_cell(11, 6).unwrap();
    m.paste_from_clipboard(0, (4, 1, 6, 1), &cp.data, false)
        .unwrap();
    let mut r = ranges(&m);
    r.sort();
    assert_eq!(r, vec!["A1:A10", "F11:F13"]);
    m.undo().unwrap();
    assert_eq!(ranges(&m), vec!["A1:A10"]);
}
