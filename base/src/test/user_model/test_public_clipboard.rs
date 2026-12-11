#![allow(clippy::unwrap_used)]

use crate::{expressions::types::Area, test::util::new_empty_model, Clipboard, UserModel};

fn copy(model: &mut UserModel, r1: i32, c1: i32, r2: i32, c2: i32) -> Clipboard {
    model.set_selected_cell(r1, c1).unwrap();
    model.set_selected_range(r1, c1, r2, c2).unwrap();
    model.copy_to_clipboard().unwrap()
}

#[test]
fn copy_and_paste_moves_formulas_and_styles() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, 2, 1, "2").unwrap();
    model.set_user_input(0, 1, 2, "=A1*10").unwrap();
    model.set_user_input(0, 2, 2, "=$A$1+A2").unwrap();
    let area = Area {
        sheet: 0,
        row: 1,
        column: 2,
        width: 1,
        height: 2,
    };
    model.update_range_style(&area, "font.b", "true").unwrap();

    let clipboard = copy(&mut model, 1, 1, 2, 2);
    assert_eq!(clipboard.sheet(), 0);
    assert_eq!(clipboard.range(), (1, 1, 2, 2));
    assert_eq!(clipboard.csv(), "1\t10\n2\t3");
    let cell = &clipboard.data()[&1][&2];
    assert_eq!(cell.text(), "=A1*10");
    assert!(cell.style().font.b);
    assert!(!cell.is_spill());
    assert!(cell.link().is_none());

    model.set_selected_cell(5, 3).unwrap();
    model.paste_clipboard(&clipboard, false).unwrap();
    assert_eq!(model.get_cell_content(0, 5, 4).unwrap(), "=C5*10");
    assert_eq!(model.get_cell_content(0, 6, 4).unwrap(), "=$A$1+C6");
    assert_eq!(model.get_formatted_cell_value(0, 5, 4).unwrap(), "10");
    assert_eq!(model.get_formatted_cell_value(0, 6, 4).unwrap(), "3");
    assert!(model.get_cell_style(0, 6, 4).unwrap().font.b);

    // One undo step
    model.undo().unwrap();
    assert_eq!(model.get_cell_content(0, 5, 4).unwrap(), "");
    assert_eq!(model.get_cell_content(0, 6, 3).unwrap(), "");
}

#[test]
fn cut_and_paste() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_user_input(0, 1, 1, "7").unwrap();
    model.set_user_input(0, 1, 2, "=A1+1").unwrap();
    let clipboard = copy(&mut model, 1, 1, 1, 1);
    model.set_selected_cell(3, 3).unwrap();
    model.paste_clipboard(&clipboard, true).unwrap();
    assert_eq!(model.get_cell_content(0, 1, 1).unwrap(), "");
    assert_eq!(model.get_cell_content(0, 3, 3).unwrap(), "7");
    // the reference follows the cut cell
    assert_eq!(model.get_cell_content(0, 1, 2).unwrap(), "=C3+1");
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "8");
}

#[test]
fn clipboard_goes_through_serde() {
    // An application can keep the clipboard outside the model
    let mut model = UserModel::from_model(new_empty_model());
    model.set_user_input(0, 1, 1, "=ROW()").unwrap();
    let clipboard = copy(&mut model, 1, 1, 1, 1);
    let json = serde_json::to_string(&clipboard).unwrap();
    let clipboard2: Clipboard = serde_json::from_str(&json).unwrap();
    assert_eq!(clipboard, clipboard2);

    let mut model2 = UserModel::from_model(new_empty_model());
    model2.set_selected_cell(4, 2).unwrap();
    model2.paste_clipboard(&clipboard2, false).unwrap();
    assert_eq!(model2.get_cell_content(0, 4, 2).unwrap(), "=ROW()");
    assert_eq!(model2.get_formatted_cell_value(0, 4, 2).unwrap(), "4");
}
