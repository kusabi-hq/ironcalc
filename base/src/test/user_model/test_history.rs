#![allow(clippy::unwrap_used)]

use crate::{expressions::types::Area, test::util::new_empty_model, UserModel};

fn cell_area(row: i32, column: i32) -> Area {
    Area {
        sheet: 0,
        row,
        column,
        width: 1,
        height: 1,
    }
}

#[test]
fn group_is_one_undo_step() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_user_input(0, 1, 1, "1.5").unwrap();
    let _ = model.flush_send_queue();
    assert_eq!(model.undo_len(), 1);

    model.begin_group();
    assert!(model.is_group_open());
    model
        .update_range_style(&cell_area(1, 1), "font.b", "true")
        .unwrap();
    model
        .update_range_style(&cell_area(1, 1), "num_fmt", "0.00")
        .unwrap();
    model.end_group().unwrap();
    assert!(!model.is_group_open());

    assert_eq!(model.undo_len(), 2);
    let style = model.get_cell_style(0, 1, 1).unwrap();
    assert!(style.font.b);
    assert_eq!(style.num_fmt, "0.00");

    model.undo().unwrap();
    let style = model.get_cell_style(0, 1, 1).unwrap();
    assert!(!style.font.b);
    assert_eq!(style.num_fmt, "general");
    assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "1.5");

    model.redo().unwrap();
    let style = model.get_cell_style(0, 1, 1).unwrap();
    assert!(style.font.b);
    assert_eq!(style.num_fmt, "0.00");
}

#[test]
fn group_is_one_send_queue_entry() {
    let mut model1 = UserModel::from_model(new_empty_model());
    model1.set_user_input(0, 1, 1, "1").unwrap();
    let first = model1.flush_send_queue();

    model1
        .group(|m| {
            m.set_user_input(0, 1, 1, "2")?;
            m.set_user_input(0, 2, 1, "=A1*10")?;
            m.update_range_style(&cell_area(2, 1), "font.i", "true")
        })
        .unwrap();
    let step = model1.flush_send_queue();
    assert_eq!(model1.get_formatted_cell_value(0, 2, 1).unwrap(), "20");

    let mut model2 = UserModel::from_model(new_empty_model());
    model2.apply_external_diffs(&first).unwrap();
    model2.apply_external_diffs(&step).unwrap();
    assert_eq!(model2.get_formatted_cell_value(0, 2, 1).unwrap(), "20");
    assert!(model2.get_cell_style(0, 2, 1).unwrap().font.i);

    // One external undo reverts the whole group
    model2.undo_external_diffs(&step).unwrap();
    assert_eq!(model2.get_formatted_cell_value(0, 1, 1).unwrap(), "1");
    assert_eq!(model2.get_formatted_cell_value(0, 2, 1).unwrap(), "");
    assert!(!model2.get_cell_style(0, 2, 1).unwrap().font.i);
}

#[test]
fn nested_groups() {
    let mut model = UserModel::from_model(new_empty_model());
    model.begin_group();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.begin_group();
    model.set_user_input(0, 1, 2, "2").unwrap();
    model.end_group().unwrap();
    // the inner group made no entry
    assert_eq!(model.undo_len(), 0);
    model.set_user_input(0, 1, 3, "=A1+B1").unwrap();
    model.end_group().unwrap();
    assert_eq!(model.undo_len(), 1);
    assert_eq!(model.get_formatted_cell_value(0, 1, 3).unwrap(), "3");

    model.undo().unwrap();
    for column in 1..=3 {
        assert_eq!(model.get_formatted_cell_value(0, 1, column).unwrap(), "");
    }
    assert!(!model.can_undo());
}

#[test]
fn group_evaluates_once_at_the_end() {
    let mut model = UserModel::from_model(new_empty_model());
    model.begin_group();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, 1, 2, "=A1+1").unwrap();
    // evaluation is paused inside the group
    assert_ne!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "2");
    model.end_group().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "2");

    // a group started while paused does not evaluate
    model.pause_evaluation();
    model.group(|m| m.set_user_input(0, 1, 1, "5")).unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "2");
    model.resume_evaluation();
    model.evaluate();
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "6");
}

#[test]
fn empty_group_pushes_nothing() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.undo().unwrap();
    let _ = model.flush_send_queue();
    model.begin_group();
    model.end_group().unwrap();
    assert_eq!(model.undo_len(), 0);
    // the redo stack was not cleared
    assert!(model.can_redo());
    assert_eq!(
        model.flush_send_queue(),
        UserModel::from_model(new_empty_model()).flush_send_queue()
    );
}

#[test]
fn group_errors() {
    let mut model = UserModel::from_model(new_empty_model());
    assert!(model.end_group().is_err());

    model.set_user_input(0, 1, 1, "1").unwrap();
    model.begin_group();
    model.set_user_input(0, 1, 1, "2").unwrap();
    assert!(model.undo().is_err());
    assert!(model.redo().is_err());
    assert!(model.apply_external_diffs(&[]).is_err());
    assert!(model.undo_external_diffs(&[]).is_err());
    model.end_group().unwrap();
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "1");

    // A failing closure still ends the group and keeps what it did as one step
    let result = model.group(|m| {
        m.set_user_input(0, 1, 2, "3")?;
        m.set_user_input(7, 1, 1, "4")
    });
    assert!(result.is_err());
    assert!(!model.is_group_open());
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "3");
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "");
}

#[test]
fn undo_external_diffs_multiple_entries() {
    let mut model1 = UserModel::from_model(new_empty_model());
    model1.set_user_input(0, 1, 1, "1").unwrap();
    model1.set_user_input(0, 1, 1, "2").unwrap();
    model1.set_columns_width(0, 2, 2, 200.0).unwrap();
    let queue = model1.flush_send_queue();

    let mut model2 = UserModel::from_model(new_empty_model());
    let default_width = model2.get_column_width(0, 2).unwrap();
    model2.apply_external_diffs(&queue).unwrap();
    assert_eq!(model2.get_formatted_cell_value(0, 1, 1).unwrap(), "2");
    assert_eq!(model2.get_column_width(0, 2).unwrap(), 200.0);

    model2.undo_external_diffs(&queue).unwrap();
    assert_eq!(model2.get_formatted_cell_value(0, 1, 1).unwrap(), "");
    assert_eq!(model2.get_column_width(0, 2).unwrap(), default_width);
    // external diffs never touch the history
    assert!(!model2.can_undo());

    // and redo again
    model2.apply_external_diffs(&queue).unwrap();
    assert_eq!(model2.get_formatted_cell_value(0, 1, 1).unwrap(), "2");
}

#[test]
fn undo_external_diffs_with_undo_entries() {
    // A queue that holds an undo entry is reverted by redoing that entry
    let mut model1 = UserModel::from_model(new_empty_model());
    model1.set_user_input(0, 1, 1, "1").unwrap();
    let first = model1.flush_send_queue();
    model1.set_user_input(0, 1, 1, "2").unwrap();
    model1.undo().unwrap();
    model1.set_user_input(0, 2, 1, "x").unwrap();
    let queue = model1.flush_send_queue();

    let mut model2 = UserModel::from_model(new_empty_model());
    model2.apply_external_diffs(&first).unwrap();
    model2.apply_external_diffs(&queue).unwrap();
    assert_eq!(model2.get_formatted_cell_value(0, 1, 1).unwrap(), "1");
    assert_eq!(model2.get_formatted_cell_value(0, 2, 1).unwrap(), "x");

    model2.undo_external_diffs(&queue).unwrap();
    assert_eq!(model2.get_formatted_cell_value(0, 1, 1).unwrap(), "1");
    assert_eq!(model2.get_formatted_cell_value(0, 2, 1).unwrap(), "");
}

#[test]
fn undo_external_diffs_on_own_queue() {
    // An application that keeps its own history: no IronCalc history at all
    let mut model = UserModel::from_model(new_empty_model());
    model.set_history_limit(Some(0));
    model.set_user_input(0, 1, 1, "10").unwrap();
    let step1 = model.flush_send_queue();
    model
        .group(|m| {
            m.set_user_input(0, 1, 2, "=A1*2")?;
            m.update_range_style(&cell_area(1, 2), "font.b", "true")
        })
        .unwrap();
    let step2 = model.flush_send_queue();
    assert!(!model.can_undo());

    model.undo_external_diffs(&step2).unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "");
    assert!(!model.get_cell_style(0, 1, 2).unwrap().font.b);
    model.undo_external_diffs(&step1).unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "");

    model.apply_external_diffs(&step1).unwrap();
    model.apply_external_diffs(&step2).unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "20");
    assert!(model.get_cell_style(0, 1, 2).unwrap().font.b);
    // none of this was recorded either
    assert!(!model.can_undo());
    assert!(!model.can_redo());
}

#[test]
fn undo_external_diffs_wrong_str() {
    let mut model = UserModel::from_model(new_empty_model());
    assert!(model.undo_external_diffs("invalid".as_bytes()).is_err());
}

#[test]
fn history_limit_zero() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_history_limit(Some(0));
    assert_eq!(model.get_history_limit(), Some(0));
    for row in 1..=10 {
        model.set_user_input(0, row, 1, "1").unwrap();
    }
    assert!(!model.can_undo());
    assert_eq!(model.undo_len(), 0);
    // undo is a no-op
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 10, 1).unwrap(), "1");
    // the send queue still has every change
    let queue = model.flush_send_queue();
    let mut model2 = UserModel::from_model(new_empty_model());
    model2.apply_external_diffs(&queue).unwrap();
    assert_eq!(model2.get_formatted_cell_value(0, 10, 1).unwrap(), "1");
}

#[test]
fn history_limit() {
    let mut model = UserModel::from_model(new_empty_model());
    for row in 1..=5 {
        model.set_user_input(0, row, 1, "1").unwrap();
    }
    assert_eq!(model.undo_len(), 5);
    model.set_history_limit(Some(3));
    assert_eq!(model.undo_len(), 3);
    model.set_user_input(0, 6, 1, "1").unwrap();
    assert_eq!(model.undo_len(), 3);
    while model.can_undo() {
        model.undo().unwrap();
    }
    // the oldest three entries were dropped
    assert_eq!(model.get_formatted_cell_value(0, 3, 1).unwrap(), "1");
    assert_eq!(model.get_formatted_cell_value(0, 4, 1).unwrap(), "");
    assert_eq!(model.redo_len(), 3);

    model.set_history_limit(None);
    assert_eq!(model.get_history_limit(), None);
}

#[test]
fn clear_history() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, 2, 1, "1").unwrap();
    model.undo().unwrap();
    assert!(model.can_undo());
    assert!(model.can_redo());
    model.clear_history();
    assert!(!model.can_undo());
    assert!(!model.can_redo());
    assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "1");
}

fn value(model: &UserModel, row: i32, column: i32) -> String {
    model.get_formatted_cell_value(0, row, column).unwrap()
}

/// A model where B1 = A1*2, B2 = A2*2, and B9 = A9*2 is made stale on purpose:
/// only an incremental evaluation leaves B9 as it is.
fn model_with_stale_cell() -> UserModel<'static> {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, 1, 2, "=A1*2").unwrap();
    model.set_user_input(0, 2, 1, "2").unwrap();
    model.set_user_input(0, 2, 2, "=A2*2").unwrap();
    model.set_user_input(0, 9, 1, "3").unwrap();
    model.set_user_input(0, 9, 2, "=A9*2").unwrap();
    model.evaluate();
    assert_eq!(value(&model, 9, 2), "6");
    // Changed behind the model's back: nothing tells it that B9 is out of date
    model
        .model
        .set_user_input(0, 9, 1, "100".to_string())
        .unwrap();
    model
}

#[test]
fn group_of_edits_evaluates_incrementally_once() {
    let mut model = model_with_stale_cell();
    model.begin_group();
    model.set_user_input(0, 1, 1, "10").unwrap();
    model.set_user_input(0, 2, 1, "20").unwrap();
    // Evaluation is paused until the group ends
    assert_eq!(value(&model, 1, 2), "2");
    assert_eq!(value(&model, 2, 2), "4");
    model.end_group().unwrap();

    assert_eq!(value(&model, 1, 2), "20");
    assert_eq!(value(&model, 2, 2), "40");
    // Only what depends on the changed cells was evaluated
    assert_eq!(value(&model, 9, 2), "6");
    assert_eq!(model.undo_len(), 7);

    model.undo().unwrap();
    assert_eq!(value(&model, 1, 2), "2");
    assert_eq!(value(&model, 2, 2), "4");
    assert_eq!(value(&model, 9, 2), "6");
    model.redo().unwrap();
    assert_eq!(value(&model, 1, 2), "20");
    assert_eq!(value(&model, 2, 2), "40");
    assert_eq!(value(&model, 9, 2), "6");
}

#[test]
fn undo_external_diffs_of_a_group_restores_values_incrementally() {
    let mut model = model_with_stale_cell();
    let _ = model.flush_send_queue();
    model.begin_group();
    model.set_user_input(0, 1, 1, "10").unwrap();
    model.set_user_input(0, 2, 1, "20").unwrap();
    model.end_group().unwrap();
    let step = model.flush_send_queue();
    assert_eq!(value(&model, 1, 2), "20");
    assert_eq!(value(&model, 2, 2), "40");

    model.undo_external_diffs(&step).unwrap();
    assert_eq!(value(&model, 1, 2), "2");
    assert_eq!(value(&model, 2, 2), "4");
    assert_eq!(value(&model, 9, 2), "6");

    model.apply_external_diffs(&step).unwrap();
    assert_eq!(value(&model, 1, 2), "20");
    assert_eq!(value(&model, 2, 2), "40");
    assert_eq!(value(&model, 9, 2), "6");
}

#[test]
fn group_with_no_history_still_fills_the_send_queue_and_evaluates_incrementally() {
    let mut model = model_with_stale_cell();
    let _ = model.flush_send_queue();
    model.set_history_limit(Some(0));
    model.begin_group();
    model.set_user_input(0, 1, 1, "10").unwrap();
    model.set_user_input(0, 2, 1, "20").unwrap();
    model.end_group().unwrap();
    assert_eq!(model.undo_len(), 0);
    assert_eq!(value(&model, 1, 2), "20");
    assert_eq!(value(&model, 9, 2), "6");
    let step = model.flush_send_queue();
    model.undo_external_diffs(&step).unwrap();
    assert_eq!(value(&model, 1, 2), "2");
    assert_eq!(value(&model, 2, 2), "4");
}
