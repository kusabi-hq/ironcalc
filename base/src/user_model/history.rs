use std::collections::HashMap;

use bitcode::{Decode, Encode};

use crate::{
    actions::{CellFormulaRewrite, NameFormulaRewrite},
    cf_types::{CfRule, ConditionalFormatting},
    types::{
        AutoFilter, Cell, Col, Color, Link, MergedCell, OutlineState, Row, SheetState, Style,
        StyleIncludes, Theme, Worksheet,
    },
};

/// Rows (or columns) `first` to `last` that go from the state `old` to the state `new`
#[derive(Clone, Encode, Decode)]
pub(crate) struct OutlineRun {
    pub(crate) first: i32,
    pub(crate) last: i32,
    pub(crate) old: OutlineState,
    pub(crate) new: OutlineState,
}

#[derive(Clone, Encode, Decode)]
pub(crate) struct RowData {
    pub(crate) row: Option<Row>,
    pub(crate) data: HashMap<i32, Cell>,
}

#[derive(Clone, Encode, Decode)]
pub(crate) struct ColumnData {
    pub(crate) column: Option<Col>,
    pub(crate) data: HashMap<i32, Cell>,
}

#[derive(Clone, Encode, Decode)]
pub(crate) enum Diff {
    // Cell diffs
    SetCellValue {
        sheet: u32,
        row: i32,
        column: i32,
        new_value: String,
        old_value: Box<Option<Cell>>,
    },
    SetArrayValue {
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        new_value: String,
        old_values: Vec<Vec<Option<Cell>>>,
    },
    RangeClearContents {
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        old_value: Vec<Vec<Option<Cell>>>,
    },
    RangeClearAll {
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        old_value: Vec<Vec<Option<Cell>>>,
        old_style: Vec<Vec<Style>>,
    },
    CellClearFormatting {
        sheet: u32,
        row: i32,
        column: i32,
        old_style: Box<Option<Style>>,
    },
    SetCellStyle {
        sheet: u32,
        row: i32,
        column: i32,
        old_value: Box<Option<Style>>,
        new_value: Box<Style>,
    },
    // Unlike `SetCellStyle`, applying a named style is recorded by name so that
    // redo re-links the cell to the style instead of copying its formatting.
    ApplyNamedStyle {
        sheet: u32,
        row: i32,
        column: i32,
        old_value: Box<Option<Style>>,
        name: String,
    },
    // Column and Row diffs
    SetColumnWidth {
        sheet: u32,
        column: i32,
        new_value: f64,
        old_value: f64,
    },
    SetColumnHidden {
        sheet: u32,
        column: i32,
        new_value: bool,
        old_value: bool,
    },
    SetRowHeight {
        sheet: u32,
        row: i32,
        new_value: f64,
        old_value: f64,
    },
    SetRowHidden {
        sheet: u32,
        row: i32,
        new_value: bool,
        old_value: bool,
    },
    SetColumnStyle {
        sheet: u32,
        column: i32,
        old_value: Box<Option<Style>>,
        new_value: Box<Style>,
    },
    SetRowStyle {
        sheet: u32,
        row: i32,
        old_value: Box<Option<Style>>,
        new_value: Box<Style>,
    },
    DeleteColumnStyle {
        sheet: u32,
        column: i32,
        old_value: Box<Option<Style>>,
    },
    DeleteRowStyle {
        sheet: u32,
        row: i32,
        old_value: Box<Option<Style>>,
    },
    InsertRows {
        sheet: u32,
        row: i32,
        count: i32,
    },
    DeleteRows {
        sheet: u32,
        row: i32,
        count: i32,
        old_data: Vec<RowData>,
    },
    InsertColumns {
        sheet: u32,
        column: i32,
        count: i32,
    },
    DeleteColumns {
        sheet: u32,
        column: i32,
        count: i32,
        old_data: Vec<ColumnData>,
    },
    DeleteSheet {
        sheet: u32,
        old_data: Box<Worksheet>,
    },
    SetFrozenRowsCount {
        sheet: u32,
        new_value: i32,
        old_value: i32,
    },
    SetFrozenColumnsCount {
        sheet: u32,
        new_value: i32,
        old_value: i32,
    },
    NewSheet {
        index: u32,
        name: String,
    },
    DuplicateSheet {
        /// Index of the sheet that was duplicated.
        source_index: u32,
        /// Index of the resulting copy (always `source_index + 1`).
        new_index: u32,
    },
    RenameSheet {
        index: u32,
        old_value: String,
        new_value: String,
    },
    MoveSheet {
        /// Index of the worksheet before the move.
        sheet_index: u32,
        /// Index the worksheet was moved to.
        new_index: u32,
    },
    SetSheetColor {
        index: u32,
        old_value: Color,
        new_value: Color,
    },
    SetSheetState {
        index: u32,
        old_value: SheetState,
        new_value: SheetState,
    },
    SetShowGridLines {
        sheet: u32,
        old_value: bool,
        new_value: bool,
    },
    SetTheme {
        old_value: Box<Theme>,
        new_value: Box<Theme>,
    },
    CreateDefinedName {
        name: String,
        scope: Option<u32>,
        value: String,
    },
    DeleteDefinedName {
        name: String,
        scope: Option<u32>,
        old_value: String,
    },
    UpdateDefinedName {
        name: String,
        scope: Option<u32>,
        old_formula: String,
        new_name: String,
        new_scope: Option<u32>,
        new_formula: String,
    },
    MoveColumns {
        sheet: u32,
        column: i32,
        column_count: i32,
        delta: i32,
    },
    MoveRows {
        sheet: u32,
        row: i32,
        row_count: i32,
        delta: i32,
    },
    SetLocale {
        old_value: String,
        new_value: String,
    },
    SetWorkbookName {
        old_value: String,
        new_value: String,
    },
    SetTimezone {
        old_value: String,
        new_value: String,
    },
    // Named style diffs
    CreateNamedStyle {
        name: String,
        style: Box<Style>,
        includes: StyleIncludes,
    },
    DeleteNamedStyle {
        name: String,
        old_xf_id: i32,
    },
    UpdateNamedStyle {
        name: String,
        new_name: String,
        old_style: Box<Style>,
        new_style: Box<Style>,
        old_includes: StyleIncludes,
        new_includes: StyleIncludes,
    },
    // Conditional formatting diffs
    AddConditionalFormatting {
        sheet: u32,
        range: String,
        rule: Box<CfRule>,
        priority: u32,
    },
    DeleteConditionalFormatting {
        sheet: u32,
        index: u32,
        old_range: String,
        old_rule: Box<CfRule>,
        old_priority: u32,
    },
    UpdateConditionalFormatting {
        sheet: u32,
        index: u32,
        old_range: String,
        old_rule: Box<CfRule>,
        old_priority: u32,
        new_range: String,
        new_rule: Box<CfRule>,
    },
    /// Sets (`new_value` is `Some`) or deletes (`new_value` is `None`) the link
    /// attached to a cell. `old_value` is the link previously in the cell if any.
    SetCellLink {
        sheet: u32,
        row: i32,
        column: i32,
        old_value: Box<Option<Link>>,
        new_value: Box<Option<Link>>,
    },
    /// Swaps the priorities of the two CF rules at `index_a` and `index_b`.
    /// `priority_a`/`priority_b` are their priorities *before* the swap.
    SwapConditionalFormattingPriority {
        sheet: u32,
        index_a: u32,
        index_b: u32,
        priority_a: u32,
        priority_b: u32,
    },
    /// Sets the full list of merged cells of a sheet: apply installs
    /// `new_value`, undo installs `old_value`. Structural actions (insert,
    /// delete or move of rows and columns) displace merged ranges on their own
    /// when they are replayed, but their undo cannot always reconstruct the
    /// original ranges; those actions push this diff with
    /// `old_value == new_value` (a no-op on apply) so that undo restores the
    /// exact previous list.
    SetMergedCells {
        sheet: u32,
        old_value: Vec<MergedCell>,
        new_value: Vec<MergedCell>,
    },
    /// The formulas (in cells and in defined names) that inserting or deleting
    /// rows or columns rewrote, with their text before. It sits right before the
    /// `InsertRows`, `DeleteRows`, `InsertColumns` or `DeleteColumns` diff it
    /// belongs to, with the positions the cells had before that change. Undo
    /// puts the old formulas back once the structural change is undone; applying
    /// it does nothing, as replaying the structural change rewrites the formulas
    /// again on its own.
    ///
    /// Variants are only ever added at the end of the enum, so that the
    /// encoding of the diffs queued by older versions is unchanged.
    RestoreFormulas {
        cells: Vec<CellFormulaRewrite>,
        names: Vec<NameFormulaRewrite>,
    },
    /// Hides and shows the rows `row_start..=row_end` of a sheet in one diff.
    /// `old_runs` and `new_runs` are the runs of hidden rows (inclusive
    /// `(first, last)` pairs, ascending) of that span before and after. Apply
    /// shows every row of the span and then hides `new_runs`; undo does the
    /// same with `old_runs`. A hide of 100,000 rows is one run, and a filter
    /// is as many runs as it has stretches of hidden rows.
    SetRowsHidden {
        sheet: u32,
        row_start: i32,
        row_end: i32,
        old_runs: Vec<(i32, i32)>,
        new_runs: Vec<(i32, i32)>,
    },
    /// A sort: the cells of the columns `column..column + width` of row
    /// `row + permutation[i]` go to row `row + i`, for each `i`, so the step costs about
    /// four bytes a row however many columns it has. Undo moves them back.
    SortRows {
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        permutation: Vec<u32>,
    },
    /// Sets or removes the filter of a sheet (`None` is no filter) and the way it is
    /// written, with the conditions of each column.
    SetAutoFilter {
        sheet: u32,
        old_value: Box<Option<AutoFilter>>,
        new_value: Box<Option<AutoFilter>>,
    },
    /// Grouping: the rows (`is_row`) or columns whose outline level, collapsed flag
    /// or hidden flag changed, as runs of neighbours that changed the same way.
    SetOutline {
        sheet: u32,
        is_row: bool,
        runs: Vec<OutlineRun>,
    },
    /// The conditional formatting rules of a sheet as they were before an insert, delete or move
    /// of rows or columns displaced their ranges (a rule whose cells are all gone is deleted).
    /// It sits right before the structural diff, like `RestoreFormulas`: undo puts the rules back
    /// once the structural change is undone; applying it does nothing, as replaying the
    /// structural change displaces the ranges again on its own.
    RestoreConditionalFormatting {
        sheet: u32,
        rules: Vec<ConditionalFormatting>,
    },
    /// The position of the summary of groups: below (rows) and right (columns) of the details
    SetOutlineSummary {
        sheet: u32,
        old_below: bool,
        old_right: bool,
        new_below: bool,
        new_right: bool,
    },
}

pub(crate) type DiffList = Vec<Diff>;

#[derive(Default)]
pub(crate) struct History {
    pub(crate) undo_stack: Vec<DiffList>,
    pub(crate) redo_stack: Vec<DiffList>,
    /// Maximum number of entries kept in the undo stack (`None` means no limit)
    pub(crate) limit: Option<usize>,
}

impl History {
    pub fn push(&mut self, diff_list: DiffList) {
        self.redo_stack = vec![];
        if self.limit == Some(0) {
            return;
        }
        self.undo_stack.push(diff_list);
        self.trim();
    }

    /// Drops the oldest entries of the undo stack until it fits the limit
    pub fn trim(&mut self) {
        if let Some(limit) = self.limit {
            if self.undo_stack.len() > limit {
                let excess = self.undo_stack.len() - limit;
                self.undo_stack.drain(..excess);
            }
            if self.redo_stack.len() > limit {
                let excess = self.redo_stack.len() - limit;
                self.redo_stack.drain(..excess);
            }
        }
    }

    pub fn clear(&mut self) {
        self.undo_stack = vec![];
        self.redo_stack = vec![];
    }

    pub fn undo(&mut self) -> Option<Vec<Diff>> {
        match self.undo_stack.pop() {
            Some(diff_list) => {
                self.redo_stack.push(diff_list.clone());
                Some(diff_list)
            }
            None => None,
        }
    }

    pub fn redo(&mut self) -> Option<Vec<Diff>> {
        match self.redo_stack.pop() {
            Some(diff_list) => {
                self.undo_stack.push(diff_list.clone());
                Some(diff_list)
            }
            None => None,
        }
    }
}

#[derive(Clone, Encode, Decode)]
pub enum DiffType {
    Undo,
    Redo,
}

#[derive(Clone, Encode, Decode)]
pub struct QueueDiffs {
    pub r#type: DiffType,
    pub list: DiffList,
}
