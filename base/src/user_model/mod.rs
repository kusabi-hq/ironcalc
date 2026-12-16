#![deny(missing_docs)]

mod autofill;
mod border;
mod border_utils;
mod clipboard;
mod common;
mod conditional_formatting;
pub(crate) mod history;
mod links;
mod merged_cells;
mod named_cell_styles;
mod outline;
mod recalc;
mod sequence_detector;
mod sort_filter;
mod ui;
mod undo_redo;

pub use common::UserModel;

#[cfg(test)]
pub use ui::SelectedView;

pub use clipboard::{Clipboard, ClipboardCell, ClipboardData, ClipboardTuple};
pub use common::BorderArea;
