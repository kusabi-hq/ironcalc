//! Where a reference to cells goes when rows or columns are inserted or deleted.
//!
//! A chart, a filter or a rule keeps the range it reads as text (`Tabelle1!$B$2:$B$13`).
//! [`Model::displace_reference`] gives that text after an insert or a delete, by the rules
//! the engine uses for the formulas of the cells: a range shrinks when rows or columns at
//! its edge are deleted and grows when they are inserted inside it, and it is `#REF!` only
//! when all of it is deleted.

use crate::{
    expressions::{
        parser::{
            new_parser_english,
            stringify::{to_string_displaced, DisplaceData},
            Node,
        },
        types::CellReferenceRC,
    },
    language::get_default_language,
    locale::get_default_locale,
    model::Model,
};

/// An insert or a delete of rows or columns, as far as references are concerned.
///
/// Rows and columns are counted from 1, as everywhere in the API. A delete of `count` rows
/// from `row` removes the rows `row..row + count`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceChange {
    /// `count` rows are inserted in `sheet`, the first of them at `row`
    InsertRows {
        /// The sheet the rows are inserted in
        sheet: u32,
        /// The first new row
        row: i32,
        /// How many rows
        count: i32,
    },
    /// `count` rows are deleted from `sheet`, starting at `row`
    DeleteRows {
        /// The sheet the rows are deleted from
        sheet: u32,
        /// The first deleted row
        row: i32,
        /// How many rows
        count: i32,
    },
    /// `count` columns are inserted in `sheet`, the first of them at `column`
    InsertColumns {
        /// The sheet the columns are inserted in
        sheet: u32,
        /// The first new column
        column: i32,
        /// How many columns
        count: i32,
    },
    /// `count` columns are deleted from `sheet`, starting at `column`
    DeleteColumns {
        /// The sheet the columns are deleted from
        sheet: u32,
        /// The first deleted column
        column: i32,
        /// How many columns
        count: i32,
    },
}

impl ReferenceChange {
    fn displace_data(&self) -> Result<DisplaceData, String> {
        let (count, first) = match *self {
            ReferenceChange::InsertRows { row, count, .. }
            | ReferenceChange::DeleteRows { row, count, .. } => (count, row),
            ReferenceChange::InsertColumns { column, count, .. }
            | ReferenceChange::DeleteColumns { column, count, .. } => (count, column),
        };
        if count < 1 || first < 1 {
            return Err("Invalid number of rows or columns".to_string());
        }
        Ok(match *self {
            ReferenceChange::InsertRows { sheet, row, count } => DisplaceData::Row {
                sheet,
                row,
                delta: count,
            },
            ReferenceChange::DeleteRows { sheet, row, count } => DisplaceData::Row {
                sheet,
                row,
                delta: -count,
            },
            ReferenceChange::InsertColumns {
                sheet,
                column,
                count,
            } => DisplaceData::Column {
                sheet,
                column,
                delta: count,
            },
            ReferenceChange::DeleteColumns {
                sheet,
                column,
                count,
            } => DisplaceData::Column {
                sheet,
                column,
                delta: -count,
            },
        })
    }
}

impl Model<'_> {
    /// The reference `reference` (`Tabelle1!$B$2:$B$13`, `'Mein Blatt'!A1`, `B:B`, `3:5`)
    /// after `change`, written the way it was: `$` signs and the sheet name are kept.
    ///
    /// * Ranges shrink when rows or columns at their edge are deleted, and grow when rows or
    ///   columns are inserted inside them: deleting row 2 from `B2:B13` gives `B2:B12`
    ///   (what was `B3:B13`), deleting row 13 gives `B2:B12`, and inserting a row at 5
    ///   gives `B2:B14`. Inserting at the first row moves the range down whole.
    /// * A range with every row or column deleted, and a single cell that is deleted, give
    ///   `#REF!`.
    /// * A reference on another sheet than `change`'s is returned as it is.
    ///
    /// A reference without a sheet name is on `home_sheet`. Fails if the text is not a
    /// reference to cells.
    ///
    /// These are the rules the formulas of the cells follow when `UserModel::insert_rows`,
    /// `delete_rows`, `insert_columns` or `delete_columns` runs.
    pub fn displace_reference(
        &self,
        reference: &str,
        home_sheet: u32,
        change: &ReferenceChange,
    ) -> Result<String, String> {
        let displace_data = change.displace_data()?;
        let worksheet_names: Vec<String> = self
            .workbook
            .worksheets
            .iter()
            .map(|s| s.get_name())
            .collect();
        let home = worksheet_names
            .get(home_sheet as usize)
            .ok_or("Invalid worksheet index")?
            .clone();
        let mut parser = new_parser_english(
            worksheet_names,
            self.workbook.get_defined_names_with_scope(),
            self.workbook.tables.clone(),
        );
        let context = CellReferenceRC {
            sheet: home,
            row: 1,
            column: 1,
        };
        let text = reference.trim();
        let node = parser.parse(text.strip_prefix('=').unwrap_or(text), &context);
        match node {
            Node::ReferenceKind { .. }
            | Node::RangeKind { .. }
            | Node::WrongReferenceKind { .. }
            | Node::WrongRangeKind { .. } => {}
            _ => return Err(format!("'{reference}' is not a reference to cells")),
        }
        Ok(to_string_displaced(
            &node,
            &context,
            &displace_data,
            get_default_locale(),
            get_default_language(),
        ))
    }
}

impl Model<'_> {
    /// The filter and the sort states of a sheet follow rows and columns that are inserted or
    /// deleted: the range moves, grows or shrinks as a reference does, the conditions of the
    /// columns move with their columns, and a filter whose range is gone is gone.
    pub(crate) fn displace_sheet_filters(&mut self, change: ReferenceChange) -> Result<(), String> {
        let sheet = match change {
            ReferenceChange::InsertRows { sheet, .. }
            | ReferenceChange::DeleteRows { sheet, .. }
            | ReferenceChange::InsertColumns { sheet, .. }
            | ReferenceChange::DeleteColumns { sheet, .. } => sheet,
        };
        let worksheet = self.workbook.worksheet(sheet)?;
        if worksheet.auto_filter.is_none() && worksheet.sort_state.is_none() {
            return Ok(());
        }
        let mut auto_filter = worksheet.auto_filter.clone();
        let mut sort_state = worksheet.sort_state.clone();
        let move_ref = |reference: &mut String| -> bool {
            match self.displace_reference(reference, sheet, &change) {
                Ok(r) if !r.contains("#REF!") => {
                    *reference = r;
                    true
                }
                _ => false,
            }
        };
        let move_state = |state: &mut Option<crate::types::SortState>| {
            if let Some(s) = state {
                let ok = move_ref(&mut s.reference)
                    && s.conditions.iter_mut().all(|c| move_ref(&mut c.reference));
                if !ok {
                    *state = None;
                }
            }
        };
        move_state(&mut sort_state);
        if let Some(filter) = &mut auto_filter {
            let old_first = crate::filter::FilterArea::of(filter)?.first_column;
            let mut reference = filter.reference.clone();
            if !move_ref(&mut reference) {
                auto_filter = None;
            } else {
                filter.reference = reference;
                let new_first = crate::filter::FilterArea::of(filter)?.first_column;
                match change {
                    ReferenceChange::InsertColumns { column, count, .. } => {
                        for c in filter.columns.iter_mut() {
                            let at = old_first + c.column_id as i32;
                            let moved = if at >= column { at + count } else { at };
                            c.column_id = (moved - new_first).max(0) as u32;
                        }
                    }
                    ReferenceChange::DeleteColumns { column, count, .. } => {
                        filter.columns.retain(|c| {
                            let at = old_first + c.column_id as i32;
                            !(at >= column && at < column + count)
                        });
                        for c in filter.columns.iter_mut() {
                            let at = old_first + c.column_id as i32;
                            let moved = if at >= column + count { at - count } else { at };
                            c.column_id = (moved - new_first).max(0) as u32;
                        }
                    }
                    _ => {}
                }
                move_state(&mut filter.sort_state);
            }
        }
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        worksheet.auto_filter = auto_filter;
        worksheet.sort_state = sort_state;
        Ok(())
    }
}
