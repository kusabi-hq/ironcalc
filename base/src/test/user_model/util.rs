#![allow(clippy::unwrap_used)]

use crate::{expressions::types::Area, types::Border, BorderArea, UserModel};

pub fn new_empty_user_model<'a>() -> UserModel<'a> {
    UserModel::new_empty("model", "en", "UTC", "en").unwrap()
}

impl<'a> UserModel<'a> {
    pub fn _set_cell_border(&mut self, cell: &str, color: &str) {
        let cell_reference = self.model._parse_reference(cell);
        let column = cell_reference.column;
        let row = cell_reference.row;
        let border_area: BorderArea = serde_json::from_str(&format!(
            r##"{{
                "item": {{
                    "style": "thin",
                    "color": "{color}"
                }},
                "type": "All"
            }}"##
        ))
        .unwrap();
        let range = &Area {
            sheet: 0,
            row,
            column,
            width: 1,
            height: 1,
        };
        self.set_area_with_border(range, &border_area).unwrap();
    }

    pub fn _set_area_border(&mut self, range: &str, color: &str, kind: &str) {
        let s: Vec<&str> = range.split(':').collect();
        let left = self.model._parse_reference(s[0]);
        let right = self.model._parse_reference(s[1]);
        let column = left.column;
        let row = left.row;
        let width = right.column - column + 1;
        let height = right.row - row + 1;
        let border_area: BorderArea = serde_json::from_str(&format!(
            r##"{{
                "item": {{
                    "style": "thin",
                    "color": "{color}"
                }},
                "type": "{kind}"
            }}"##
        ))
        .unwrap();
        let range = &Area {
            sheet: 0,
            row,
            column,
            width,
            height,
        };
        self.set_area_with_border(range, &border_area).unwrap();
    }

    pub fn _get_cell_border(&self, cell: &str) -> Border {
        let cell_reference = self.model._parse_reference(cell);
        let column = cell_reference.column;
        let row = cell_reference.row;
        let style = self.get_cell_style(0, row, column).unwrap();
        style.border
    }

    pub fn _get_cell_actual_border(&self, cell: &str) -> Border {
        let cell_reference = self.model._parse_reference(cell);
        let column = cell_reference.column;
        let row = cell_reference.row;
        let style = self.model.get_style_for_cell(0, row, column).unwrap();
        style.border
    }
}

/// Builds a model with `setup`, runs `op` on it and checks what `probe` sees at each stage, through every route:
///
/// * after the operation, after `undo` and after `redo` on the model itself;
/// * in a second model that replays the queued diffs with `apply_external_diffs`;
/// * in that second model with `undo_external_diffs` and then `apply_external_diffs` again.
///
pub fn check_history<P: PartialEq + std::fmt::Debug>(
    setup: impl FnOnce(&mut UserModel),
    op: impl FnOnce(&mut UserModel),
    probe: impl Fn(&UserModel) -> P,
) {
    let mut model = new_empty_user_model();
    setup(&mut model);
    let model = &mut model;
    let mut remote = new_empty_user_model();
    remote
        .apply_external_diffs(&model.flush_send_queue())
        .unwrap();
    let before = probe(model);
    assert_eq!(probe(&remote), before, "the remote model starts equal");

    op(model);
    let after = probe(model);
    let step = model.flush_send_queue();

    // The second model replays the step
    remote.apply_external_diffs(&step).unwrap();
    assert_eq!(probe(&remote), after, "apply_external_diffs");
    remote.undo_external_diffs(&step).unwrap();
    assert_eq!(probe(&remote), before, "undo_external_diffs");
    remote.apply_external_diffs(&step).unwrap();
    assert_eq!(probe(&remote), after, "apply_external_diffs again");

    // Undo and redo, here and through the queue
    model.undo().unwrap();
    assert_eq!(probe(model), before, "undo");
    let undo = model.flush_send_queue();
    remote.apply_external_diffs(&undo).unwrap();
    assert_eq!(probe(&remote), before, "the undo in the queue");
    model.redo().unwrap();
    assert_eq!(probe(model), after, "redo");
    let redo = model.flush_send_queue();
    remote.apply_external_diffs(&redo).unwrap();
    assert_eq!(probe(&remote), after, "the redo in the queue");
}
