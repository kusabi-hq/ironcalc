#![deny(missing_docs)]

//! Which cells the actions of a `UserModel` changed since the last evaluation,
//! so that it evaluates only what they affect (see `Model::evaluate_changes`).

use crate::expressions::types::Area;

use super::history::Diff;

/// What changed since the last evaluation
#[derive(Default)]
pub(crate) enum Pending {
    /// Nothing that changes a value
    #[default]
    Nothing,
    /// The content of these areas
    Areas(Vec<Area>),
    /// Something else, like the structure of the workbook: only a full
    /// evaluation is right
    Full,
}

impl Pending {
    /// Takes note of what applying, or undoing, `diffs` changes
    pub(crate) fn note(&mut self, diffs: &[Diff]) {
        for diff in diffs {
            if matches!(self, Pending::Full) {
                return;
            }
            match change_of(diff) {
                Change::None => {}
                Change::Area(area) => match self {
                    Pending::Nothing => *self = Pending::Areas(vec![area]),
                    Pending::Areas(areas) => areas.push(area),
                    Pending::Full => {}
                },
                Change::Full => *self = Pending::Full,
            }
        }
    }
}

enum Change {
    None,
    Area(Area),
    Full,
}

fn change_of(diff: &Diff) -> Change {
    match diff {
        Diff::SetCellValue {
            sheet, row, column, ..
        } => Change::Area(Area {
            sheet: *sheet,
            row: *row,
            column: *column,
            width: 1,
            height: 1,
        }),
        Diff::RangeClearContents {
            sheet,
            row,
            column,
            width,
            height,
            ..
        }
        | Diff::RangeClearAll {
            sheet,
            row,
            column,
            width,
            height,
            ..
        } => Change::Area(Area {
            sheet: *sheet,
            row: *row,
            column: *column,
            width: *width,
            height: *height,
        }),
        // The rows a filter hides are the ones SUBTOTAL skips as filtered
        Diff::SetAutoFilter {
            sheet,
            old_value,
            new_value,
        } => {
            let rows = |f: &Option<crate::types::AutoFilter>| {
                f.as_ref()
                    .and_then(|f| crate::filter::FilterArea::of(f).ok())
                    .map(|a| (a.header_row, a.last_row))
            };
            match (rows(old_value), rows(new_value)) {
                (None, None) => Change::None,
                (a, b) => {
                    let first = a.map(|x| x.0).into_iter().chain(b.map(|x| x.0)).min().unwrap_or(1);
                    let last = a.map(|x| x.1).into_iter().chain(b.map(|x| x.1)).max().unwrap_or(1);
                    Change::Area(Area {
                        sheet: *sheet,
                        row: first,
                        column: 1,
                        width: crate::constants::LAST_COLUMN,
                        height: last - first + 1,
                    })
                }
            }
        }
        // The cells of the sorted rows are other cells now
        Diff::SortRows {
            sheet,
            row,
            column,
            width,
            permutation,
        } => Change::Area(Area {
            sheet: *sheet,
            row: *row,
            column: *column,
            width: *width,
            height: permutation.len() as i32,
        }),
        // SUBTOTAL reads the rows that are hidden: the readers of these rows run again
        Diff::SetRowsHidden {
            sheet,
            row_start,
            row_end,
            ..
        } => Change::Area(Area {
            sheet: *sheet,
            row: *row_start,
            column: 1,
            width: crate::constants::LAST_COLUMN,
            height: *row_end - *row_start + 1,
        }),
        // Formatting and the view: no value depends on them
        Diff::CellClearFormatting { .. }
        | Diff::SetCellStyle { .. }
        | Diff::ApplyNamedStyle { .. }
        | Diff::SetColumnWidth { .. }
        | Diff::SetColumnHidden { .. }
        | Diff::SetRowHeight { .. }
        | Diff::SetColumnStyle { .. }
        | Diff::SetRowStyle { .. }
        | Diff::DeleteColumnStyle { .. }
        | Diff::DeleteRowStyle { .. }
        | Diff::SetFrozenRowsCount { .. }
        | Diff::SetFrozenColumnsCount { .. }
        | Diff::SetSheetColor { .. }
        | Diff::SetShowGridLines { .. }
        | Diff::SetTheme { .. }
        | Diff::SetWorkbookName { .. }
        | Diff::CreateNamedStyle { .. }
        | Diff::DeleteNamedStyle { .. }
        | Diff::UpdateNamedStyle { .. }
        | Diff::SetCellLink { .. }
        // Conditional formats are evaluated by every evaluation
        | Diff::AddConditionalFormatting { .. }
        | Diff::DeleteConditionalFormatting { .. }
        | Diff::UpdateConditionalFormatting { .. }
        | Diff::SwapConditionalFormattingPriority { .. }
        | Diff::SetOutlineSummary { .. } => Change::None,
        // Hidden rows change SUBTOTAL; arrays, merges, structure, names,
        // sheets, locale and timezone need a full evaluation
        _ => Change::Full,
    }
}
