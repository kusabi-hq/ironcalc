#![allow(clippy::unwrap_used)]

use crate::{
    test::user_model::util::new_empty_user_model,
    types::{Alignment, HorizontalAlignment, Style},
    UserModel,
};

fn indent_of(model: &UserModel, row: i32, column: i32) -> u8 {
    model
        .get_cell_style(0, row, column)
        .unwrap()
        .alignment
        .map(|a| a.indent)
        .unwrap_or(0)
}

#[test]
fn indent_is_set_for_a_range_and_undone() {
    let mut model = new_empty_user_model();
    let range = crate::expressions::types::Area {
        sheet: 0,
        row: 1,
        column: 1,
        width: 2,
        height: 2,
    };
    model
        .update_range_style(&range, "alignment.indent", "3")
        .unwrap();
    for (r, c) in [(1, 1), (1, 2), (2, 1), (2, 2)] {
        assert_eq!(indent_of(&model, r, c), 3);
    }
    // general becomes left, as in Excel
    let alignment = model.get_cell_style(0, 1, 1).unwrap().alignment.unwrap();
    assert_eq!(alignment.horizontal, HorizontalAlignment::Left);
    assert_eq!(indent_of(&model, 3, 1), 0);

    // another alignment is kept
    model
        .update_range_style(&range, "alignment.horizontal", "right")
        .unwrap();
    model
        .update_range_style(&range, "alignment.indent", "15")
        .unwrap();
    let alignment = model.get_cell_style(0, 2, 2).unwrap().alignment.unwrap();
    assert_eq!(
        (alignment.horizontal, alignment.indent),
        (HorizontalAlignment::Right, 15)
    );

    model.undo().unwrap();
    assert_eq!(indent_of(&model, 2, 2), 3);
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(indent_of(&model, 1, 1), 0);
    model.redo().unwrap();
    model.redo().unwrap();
    model.redo().unwrap();
    assert_eq!(indent_of(&model, 2, 2), 15);

    // Zero takes it off
    model
        .update_range_style(&range, "alignment.indent", "0")
        .unwrap();
    assert_eq!(indent_of(&model, 2, 2), 0);
}

#[test]
fn indent_is_limited_to_fifteen() {
    let mut model = new_empty_user_model();
    let range = crate::expressions::types::Area {
        sheet: 0,
        row: 1,
        column: 1,
        width: 1,
        height: 1,
    };
    for bad in ["16", "-1", "x", "", "255"] {
        assert!(
            model
                .update_range_style(&range, "alignment.indent", bad)
                .is_err(),
            "{bad}"
        );
    }
    assert_eq!(indent_of(&model, 1, 1), 0);
}

#[test]
fn indent_travels_in_the_diffs() {
    let mut model = new_empty_user_model();
    let mut remote = new_empty_user_model();
    let range = crate::expressions::types::Area {
        sheet: 0,
        row: 2,
        column: 2,
        width: 1,
        height: 3,
    };
    model
        .update_range_style(&range, "alignment.indent", "4")
        .unwrap();
    let step = model.flush_send_queue();
    model.undo().unwrap();
    let undo = model.flush_send_queue();
    model.redo().unwrap();
    let redo = model.flush_send_queue();

    remote.apply_external_diffs(&step).unwrap();
    assert_eq!(indent_of(&remote, 4, 2), 4);
    remote.apply_external_diffs(&undo).unwrap();
    assert_eq!(indent_of(&remote, 4, 2), 0);
    remote.apply_external_diffs(&redo).unwrap();
    assert_eq!(indent_of(&remote, 4, 2), 4);
    remote.undo_external_diffs(&redo).unwrap();
    assert_eq!(indent_of(&remote, 4, 2), 0);
}

#[test]
fn indent_is_part_of_the_style_json() {
    let alignment = Alignment {
        indent: 2,
        ..Default::default()
    };
    let json = serde_json::to_string(&alignment).unwrap();
    assert!(json.contains("\"indent\":2"), "{json}");
    let zero = serde_json::to_string(&Alignment::default()).unwrap();
    assert!(!zero.contains("indent"));
    let back: Alignment = serde_json::from_str("{}").unwrap();
    assert_eq!(back.indent, 0);
    let _ = Style::default();
}
