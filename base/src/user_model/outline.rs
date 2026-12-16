#![deny(missing_docs)]

//! Grouping of rows and columns: `group_rows`, `ungroup_rows`, `collapse_rows`...

use std::collections::{BTreeSet, HashMap};

use crate::{
    outline::{last_index, MAX_OUTLINE_LEVEL},
    types::OutlineState,
    UserModel,
};

use super::history::{Diff, OutlineRun};

type OutlineMap = HashMap<i32, OutlineState>;

fn state(map: &OutlineMap, i: i32) -> OutlineState {
    map.get(&i).copied().unwrap_or_default()
}

fn put(map: &mut OutlineMap, i: i32, s: OutlineState) {
    if s == OutlineState::default() {
        map.remove(&i);
    } else {
        map.insert(i, s);
    }
}

/// The indices of the details of the group of the summary row (or column) `summary`:
/// the neighbours on the side of the details, that have a higher level
fn detail_span(
    map: &OutlineMap,
    summary: i32,
    summary_after: bool,
    max: i32,
) -> Option<(i32, i32)> {
    let level = state(map, summary).level;
    let step = if summary_after { -1 } else { 1 };
    let mut i = summary + step;
    let mut count = 0;
    while i >= 1 && i <= max && state(map, i).level > level {
        i += step;
        count += 1;
    }
    if count == 0 {
        return None;
    }
    let end = i - step;
    Some((end.min(summary + step), end.max(summary + step)))
}

/// Whether the detail `i` is hidden by a collapsed group nested inside the group of `summary`
fn hidden_by_nested(map: &OutlineMap, i: i32, summary: i32, summary_after: bool) -> bool {
    let sd = if summary_after { 1 } else { -1 };
    let base = state(map, summary).level;
    let level = state(map, i).level;
    for m in (base + 2)..=level {
        let mut j = i;
        while state(map, j).level >= m {
            j += sd;
        }
        if state(map, j).collapsed {
            return true;
        }
    }
    false
}

fn diff_maps(old: &OutlineMap, new: &OutlineMap) -> Vec<OutlineRun> {
    let keys: BTreeSet<i32> = old.keys().chain(new.keys()).copied().collect();
    let mut runs: Vec<OutlineRun> = vec![];
    for k in keys {
        let (o, n) = (state(old, k), state(new, k));
        if o == n {
            continue;
        }
        match runs.last_mut() {
            Some(run) if run.last + 1 == k && run.old == o && run.new == n => run.last = k,
            _ => runs.push(OutlineRun {
                first: k,
                last: k,
                old: o,
                new: n,
            }),
        }
    }
    runs
}

impl UserModel<'_> {
    fn outline_check_range(is_row: bool, first: i32, last: i32) -> Result<(), String> {
        let max = last_index(is_row);
        if first < 1 || last > max || first > last {
            return Err(format!(
                "Invalid {} range: {first}:{last}",
                if is_row { "row" } else { "column" }
            ));
        }
        Ok(())
    }

    /// Applies a change of the outline map as one history step
    fn outline_edit<F>(&mut self, sheet: u32, is_row: bool, edit: F) -> Result<(), String>
    where
        F: FnOnce(&mut OutlineMap, bool) -> Result<(), String>,
    {
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        let old = worksheet.outline_map(is_row);
        let summary_after = if is_row {
            worksheet.outline_summary_below
        } else {
            worksheet.outline_summary_right
        };
        let mut new = old.clone();
        edit(&mut new, summary_after)?;
        let runs = diff_maps(&old, &new);
        if runs.is_empty() {
            return Ok(());
        }
        for run in &runs {
            let n = (run.last - run.first + 1) as usize;
            worksheet.set_outline_states(is_row, run.first, &vec![run.new; n]);
        }
        self.push_diff_list(vec![Diff::SetOutline {
            sheet,
            is_row,
            runs,
        }]);
        self.evaluate_if_not_paused();
        Ok(())
    }

    fn outline_group(
        &mut self,
        sheet: u32,
        is_row: bool,
        first: i32,
        last: i32,
        group: bool,
    ) -> Result<(), String> {
        Self::outline_check_range(is_row, first, last)?;
        self.outline_edit(sheet, is_row, |map, summary_after| {
            for i in first..=last {
                let mut s = state(map, i);
                if group {
                    if s.level >= MAX_OUTLINE_LEVEL {
                        return Err("A group can have at most eight levels".to_string());
                    }
                    s.level += 1;
                } else if s.level > 0 {
                    s.level -= 1;
                    if s.level == 0 {
                        s.hidden = false;
                    }
                }
                put(map, i, s);
            }
            if !group {
                // The summary of a group that is gone is not collapsed any more
                let max = last_index(is_row);
                for i in (first - 1).max(1)..=(last + 1).min(max) {
                    let s = state(map, i);
                    if s.collapsed {
                        let still = detail_span(map, i, summary_after, max)
                            .is_some_and(|(a, _)| state(map, a).hidden);
                        if !still {
                            put(
                                map,
                                i,
                                OutlineState {
                                    collapsed: false,
                                    ..s
                                },
                            );
                        }
                    }
                }
            }
            Ok(())
        })
    }

    fn outline_collapse(
        &mut self,
        sheet: u32,
        is_row: bool,
        summary: i32,
        collapse: bool,
    ) -> Result<(), String> {
        Self::outline_check_range(is_row, summary, summary)?;
        self.outline_edit(sheet, is_row, |map, summary_after| {
            let max = last_index(is_row);
            let (a, b) = detail_span(map, summary, summary_after, max)
                .ok_or_else(|| "There is no group to collapse or expand".to_string())?;
            for i in a..=b {
                let mut s = state(map, i);
                s.hidden = collapse || hidden_by_nested(map, i, summary, summary_after);
                put(map, i, s);
            }
            let mut s = state(map, summary);
            s.collapsed = collapse;
            put(map, summary, s);
            Ok(())
        })
    }

    fn outline_show_level(&mut self, sheet: u32, is_row: bool, level: u8) -> Result<(), String> {
        if !(1..=MAX_OUTLINE_LEVEL + 1).contains(&level) {
            return Err(format!("The outline level {level} is not between 1 and 8"));
        }
        self.outline_edit(sheet, is_row, |map, summary_after| {
            let max = last_index(is_row);
            let grouped: Vec<i32> = map
                .iter()
                .filter(|(_, s)| s.level > 0)
                .map(|(i, _)| *i)
                .collect();
            let mut candidates: BTreeSet<i32> = map
                .iter()
                .filter(|(_, s)| s.collapsed)
                .map(|(i, _)| *i)
                .collect();
            let sd = if summary_after { 1 } else { -1 };
            for &i in &grouped {
                let mut s = state(map, i);
                s.hidden = s.level >= level;
                put(map, i, s);
                let c = i + sd;
                if c >= 1 && c <= max {
                    candidates.insert(c);
                }
            }
            for c in candidates {
                let detail = state(map, c - sd);
                let s = state(map, c);
                let collapsed = detail.level > s.level && detail.hidden;
                put(map, c, OutlineState { collapsed, ..s });
            }
            Ok(())
        })
    }

    /// Groups the rows `first` to `last` (adds one outline level, up to eight)
    pub fn group_rows(&mut self, sheet: u32, first: i32, last: i32) -> Result<(), String> {
        self.outline_group(sheet, true, first, last, true)
    }

    /// Removes one outline level from the rows `first` to `last`. Rows that are no longer in
    /// a group are shown.
    pub fn ungroup_rows(&mut self, sheet: u32, first: i32, last: i32) -> Result<(), String> {
        self.outline_group(sheet, true, first, last, false)
    }

    /// Groups the columns `first` to `last` (adds one outline level, up to eight)
    pub fn group_columns(&mut self, sheet: u32, first: i32, last: i32) -> Result<(), String> {
        self.outline_group(sheet, false, first, last, true)
    }

    /// Removes one outline level from the columns `first` to `last`
    pub fn ungroup_columns(&mut self, sheet: u32, first: i32, last: i32) -> Result<(), String> {
        self.outline_group(sheet, false, first, last, false)
    }

    /// Collapses the group of the summary row `row` (the row of its minus button): its details
    /// are hidden and the row is marked collapsed
    pub fn collapse_rows(&mut self, sheet: u32, row: i32) -> Result<(), String> {
        self.outline_collapse(sheet, true, row, true)
    }

    /// Expands the group of the summary row `row`. Groups inside it that were collapsed stay so.
    pub fn expand_rows(&mut self, sheet: u32, row: i32) -> Result<(), String> {
        self.outline_collapse(sheet, true, row, false)
    }

    /// Collapses the group of the summary column `column`
    pub fn collapse_columns(&mut self, sheet: u32, column: i32) -> Result<(), String> {
        self.outline_collapse(sheet, false, column, true)
    }

    /// Expands the group of the summary column `column`
    pub fn expand_columns(&mut self, sheet: u32, column: i32) -> Result<(), String> {
        self.outline_collapse(sheet, false, column, false)
    }

    /// The level buttons: shows the rows of the levels below `level` (1 to 8) and hides the
    /// details of the deeper ones.
    pub fn show_row_outline_level(&mut self, sheet: u32, level: u8) -> Result<(), String> {
        self.outline_show_level(sheet, true, level)
    }

    /// The level buttons for columns, see [UserModel::show_row_outline_level]
    pub fn show_column_outline_level(&mut self, sheet: u32, level: u8) -> Result<(), String> {
        self.outline_show_level(sheet, false, level)
    }

    /// The outline level of a row, 0 to 7
    pub fn get_row_outline_level(&self, sheet: u32, row: i32) -> Result<u8, String> {
        Ok(self
            .model
            .workbook
            .worksheet(sheet)?
            .get_row_outline(row)
            .level)
    }

    /// Whether a row is the summary row of a collapsed group
    pub fn is_row_collapsed(&self, sheet: u32, row: i32) -> Result<bool, String> {
        Ok(self
            .model
            .workbook
            .worksheet(sheet)?
            .get_row_outline(row)
            .collapsed)
    }

    /// The outline level of a column, 0 to 7
    pub fn get_column_outline_level(&self, sheet: u32, column: i32) -> Result<u8, String> {
        Ok(self
            .model
            .workbook
            .worksheet(sheet)?
            .get_column_outline(column)
            .level)
    }

    /// Whether a column is the summary column of a collapsed group
    pub fn is_column_collapsed(&self, sheet: u32, column: i32) -> Result<bool, String> {
        Ok(self
            .model
            .workbook
            .worksheet(sheet)?
            .get_column_outline(column)
            .collapsed)
    }

    /// The highest outline levels in use: rows and columns
    pub fn get_max_outline_levels(&self, sheet: u32) -> Result<(u8, u8), String> {
        let ws = self.model.workbook.worksheet(sheet)?;
        Ok((ws.max_row_outline_level(), ws.max_column_outline_level()))
    }

    /// Whether the summary row of a group is below its details, and the summary column right
    /// of them: `(below, right)`
    pub fn get_outline_summary(&self, sheet: u32) -> Result<(bool, bool), String> {
        let ws = self.model.workbook.worksheet(sheet)?;
        Ok((ws.outline_summary_below, ws.outline_summary_right))
    }

    /// Sets where the summary of the groups is: below the details of rows, right of those of
    /// columns
    pub fn set_outline_summary(
        &mut self,
        sheet: u32,
        below: bool,
        right: bool,
    ) -> Result<(), String> {
        let ws = self.model.workbook.worksheet_mut(sheet)?;
        let diff = Diff::SetOutlineSummary {
            sheet,
            old_below: ws.outline_summary_below,
            old_right: ws.outline_summary_right,
            new_below: below,
            new_right: right,
        };
        ws.outline_summary_below = below;
        ws.outline_summary_right = right;
        self.push_diff_list(vec![diff]);
        Ok(())
    }
}
