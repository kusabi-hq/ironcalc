use crate::{
    expressions::types::Area,
    expressions::utils::number_to_column,
    filter::{FilterArea, FilterValues},
    sort::{SortKey, SortOptions},
    types::{AutoFilter, FilterColumn, FilterCriteria},
};

use super::{common::UserModel, history::Diff};

impl UserModel<'_> {
    /// Sorts the rows of `range` by `keys`, as one step of the history.
    ///
    /// * `keys` are the levels of the sort, first the most important: from 1 to 64 columns
    ///   (counted in the sheet) of the range, each with a direction. See [SortKey].
    /// * With `options.has_header` the first row of the range stays where it is.
    /// * The order is Excel's: numbers, text, `FALSE` and `TRUE`, errors, with the empty cells
    ///   last in both directions. Text is ordered by [compare_text](crate::compare_text), and
    ///   by case too when `options.case_sensitive`. Rows with equal keys keep their order.
    /// * Cells move whole, with their styles. A formula moves as a copy does: its relative
    ///   references shift by the distance it moved, an absolute one stays. Links move with
    ///   their cells; row heights do not.
    /// * Rows that are hidden stay where they are, and the visible rows are sorted among the
    ///   visible places.
    ///
    /// The values sorted by are those of the last evaluation. The model is evaluated again
    /// after the sort unless the evaluation is paused.
    ///
    /// The step holds the permutation of the rows, about four bytes for each row of the range
    /// whatever its width, so a sort of 100,000 rows undoes and redoes from 400 KB.
    ///
    /// Fails, and changes nothing, if
    /// * a merged cell in the range is not one row tall, or not the same in every row that moves
    ///   ([SORT_MERGED_CELLS_ERROR](crate::SORT_MERGED_CELLS_ERROR));
    /// * part of an array formula is in the range
    ///   ([SORT_ARRAY_ERROR](crate::SORT_ARRAY_ERROR));
    /// * the range is not valid, or a key is not a column of it.
    ///
    /// A sort that does not change the order of the rows leaves the history alone.
    pub fn sort_range(
        &mut self,
        sheet: u32,
        range: &Area,
        keys: &[SortKey],
        options: &SortOptions,
    ) -> Result<(), String> {
        let plan = self.model.plan_sort(sheet, range, keys, options)?;
        if plan.is_identity() {
            return Ok(());
        }
        self.model.apply_row_permutation(
            sheet,
            plan.first_row,
            range.column,
            range.width,
            &plan.source_of,
            false,
        )?;
        self.push_diff_list(vec![Diff::SortRows {
            sheet,
            row: plan.first_row,
            column: range.column,
            width: range.width,
            permutation: plan.source_of,
        }]);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// The filter of the sheet, if it has one
    pub fn get_auto_filter(&self, sheet: u32) -> Result<Option<AutoFilter>, String> {
        Ok(self.model.workbook.worksheet(sheet)?.auto_filter.clone())
    }

    /// Switches the filter of the sheet on for `range`, whose first row holds the buttons: one
    /// step. The filter has no conditions, and no row is hidden or shown. A filter that was on
    /// is replaced, and its conditions and the rows it hid are forgotten as they are: use
    /// [UserModel::remove_auto_filter] first to show them.
    ///
    /// Fails if the range is a single row or empty.
    pub fn set_auto_filter(&mut self, sheet: u32, range: &Area) -> Result<(), String> {
        if range.sheet != sheet
            || range.row < 1
            || range.column < 1
            || range.width < 1
            || range.height < 2
        {
            return Err("A filter needs a header row and at least one row below it".to_string());
        }
        let first = number_to_column(range.column).ok_or("Invalid range")?;
        let last = number_to_column(range.column + range.width - 1).ok_or("Invalid range")?;
        let filter = AutoFilter {
            reference: format!(
                "{first}{}:{last}{}",
                range.row,
                range.row + range.height - 1
            ),
            ..Default::default()
        };
        self.change_filter(sheet, Some(filter), false)
    }

    /// Switches the filter off, as one step, and shows the rows it hid
    pub fn remove_auto_filter(&mut self, sheet: u32) -> Result<(), String> {
        if self.model.workbook.worksheet(sheet)?.auto_filter.is_none() {
            return Ok(());
        }
        self.change_filter(sheet, None, true)
    }

    /// Sets the condition of `column` (counted from 1 in the sheet, inside the filter's range)
    /// and applies the filter, as one step: the rows that do not pass the conditions of every
    /// column are hidden, and the others shown, including those hidden by hand. The
    /// hiding is written as ranges of rows.
    ///
    /// Fails if the sheet has no filter or the column is not in it.
    pub fn set_filter(
        &mut self,
        sheet: u32,
        column: i32,
        criteria: FilterCriteria,
    ) -> Result<(), String> {
        let mut filter = self.filter_of(sheet)?;
        let id = Self::filter_column_id(&filter, column)?;
        if let FilterCriteria::Top10 { value, .. } = &criteria {
            if value.is_nan() || *value <= 0.0 {
                return Err("A top or bottom filter needs a number above zero".to_string());
            }
        }
        match filter.columns.iter_mut().find(|c| c.column_id == id) {
            Some(c) => c.criteria = Some(criteria),
            None => filter.columns.push(FilterColumn {
                column_id: id,
                hidden_button: false,
                criteria: Some(criteria),
                extension_xml: None,
            }),
        }
        self.change_filter(sheet, Some(filter), true)
    }

    /// Clears the condition of `column` (counted from 1 in the sheet), or of every column with
    /// `None`, and applies the filter, as one step: the rows it hid are shown.
    pub fn clear_filter(&mut self, sheet: u32, column: Option<i32>) -> Result<(), String> {
        let mut filter = self.filter_of(sheet)?;
        let only = match column {
            Some(c) => Some(Self::filter_column_id(&filter, c)?),
            None => None,
        };
        for c in filter.columns.iter_mut() {
            if only.is_none() || only == Some(c.column_id) {
                c.criteria = None;
            }
        }
        filter
            .columns
            .retain(|c| c.criteria.is_some() || c.hidden_button || c.extension_xml.is_some());
        self.change_filter(sheet, Some(filter), true)
    }

    /// Applies the conditions of the filter again, as one step: for after cells were edited
    pub fn reapply_filter(&mut self, sheet: u32) -> Result<(), String> {
        let filter = self.filter_of(sheet)?;
        self.change_filter(sheet, Some(filter), true)
    }

    /// The values of `column` (counted from 1 in the sheet) for the list in the dropdown of its
    /// button: the distinct displayed texts with how many cells show each, in the order of a
    /// sort, from the rows that pass the conditions of the other columns. At most
    /// [MAX_FILTER_VALUES](crate::MAX_FILTER_VALUES) of them, and `truncated` says if there are
    /// more.
    pub fn filter_values(&self, sheet: u32, column: i32) -> Result<FilterValues, String> {
        self.model.filter_values(sheet, column)
    }

    fn filter_of(&self, sheet: u32) -> Result<AutoFilter, String> {
        self.model
            .workbook
            .worksheet(sheet)?
            .auto_filter
            .clone()
            .ok_or_else(|| "The sheet has no filter".to_string())
    }

    fn filter_column_id(filter: &AutoFilter, column: i32) -> Result<u32, String> {
        let area = FilterArea::of(filter)?;
        if column < area.first_column || column > area.last_column {
            return Err(format!("Column {column} is not in the filter"));
        }
        Ok((column - area.first_column) as u32)
    }

    /// Replaces the filter of the sheet and, if `apply`, hides and shows the rows to match it,
    /// all as one step of two diffs: the filter and the rows as runs.
    fn change_filter(
        &mut self,
        sheet: u32,
        new: Option<AutoFilter>,
        apply: bool,
    ) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet(sheet)?;
        let old = worksheet.auto_filter.clone();
        let old_rows = match &old {
            Some(f) => FilterArea::of(f)?.data_rows(),
            None => None,
        };
        let new_area = match &new {
            Some(f) => Some(FilterArea::of(f)?),
            None => None,
        };
        let new_rows = new_area.and_then(|a| a.data_rows());
        // The rows this step may touch
        let span = match (old_rows, new_rows) {
            (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
            (a, b) => a.or(b),
        };
        let mut diffs = vec![Diff::SetAutoFilter {
            sheet,
            old_value: Box::new(old),
            new_value: Box::new(new.clone()),
        }];
        if let (true, Some((first, last))) = (apply, span) {
            let pass = match &new {
                Some(f) => self.model.evaluate_filter(sheet, f, None)?,
                None => vec![],
            };
            let in_new = new_rows;
            let old_runs = worksheet.hidden_row_runs(first, last);
            // The rows of the span that are in neither filter keep their state
            let mut hidden: Vec<(i32, i32)> = Vec::new();
            let push = |row: i32, h: bool, hidden: &mut Vec<(i32, i32)>| {
                if h {
                    match hidden.last_mut() {
                        Some((_, end)) if *end + 1 == row => *end = row,
                        _ => hidden.push((row, row)),
                    }
                }
            };
            let mut old_iter = old_runs.iter().peekable();
            for row in first..=last {
                while old_iter.peek().is_some_and(|r| r.1 < row) {
                    old_iter.next();
                }
                let was_hidden = old_iter.peek().is_some_and(|r| r.0 <= row);
                let h = match in_new {
                    Some((nf, nl)) if row >= nf && row <= nl => !pass[(row - nf) as usize],
                    _ if old_rows.is_some_and(|(of, ol)| row >= of && row <= ol) => false,
                    _ => was_hidden,
                };
                push(row, h, &mut hidden);
            }
            if hidden != old_runs {
                diffs.push(Diff::SetRowsHidden {
                    sheet,
                    row_start: first,
                    row_end: last,
                    old_runs,
                    new_runs: hidden.clone(),
                });
                self.model
                    .workbook
                    .worksheet_mut(sheet)?
                    .set_hidden_row_runs(first, last, &hidden)?;
            }
        }
        self.model.workbook.worksheet_mut(sheet)?.auto_filter = new;
        self.push_diff_list(diffs);
        self.evaluate_if_not_paused();
        Ok(())
    }
}
