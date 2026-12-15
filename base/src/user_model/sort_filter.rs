use crate::{
    expressions::types::Area,
    sort::{SortKey, SortOptions},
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
}
