//! Row and column grouping (outline levels) of a worksheet

use std::collections::HashMap;

use crate::constants::{self, LAST_COLUMN, LAST_ROW};
use crate::types::{Col, OutlineState, Row, Worksheet};

/// The highest outline level of a row or column (Excel shows eight levels, 1 to 8)
pub const MAX_OUTLINE_LEVEL: u8 = 7;

impl Worksheet {
    /// The outline state of a row
    pub fn get_row_outline(&self, row: i32) -> OutlineState {
        self.rows
            .iter()
            .find(|r| r.r == row)
            .map(|r| OutlineState {
                level: r.outline_level,
                collapsed: r.collapsed,
                hidden: r.hidden,
            })
            .unwrap_or_default()
    }

    /// The outline state of a column
    pub fn get_column_outline(&self, column: i32) -> OutlineState {
        self.cols
            .iter()
            .find(|c| c.min <= column && column <= c.max)
            .map(|c| OutlineState {
                level: c.outline_level,
                collapsed: c.collapsed,
                hidden: c.hidden,
            })
            .unwrap_or_default()
    }

    /// The highest outline level used by a row
    pub fn max_row_outline_level(&self) -> u8 {
        self.rows.iter().map(|r| r.outline_level).max().unwrap_or(0)
    }

    /// The highest outline level used by a column
    pub fn max_column_outline_level(&self) -> u8 {
        self.cols.iter().map(|c| c.outline_level).max().unwrap_or(0)
    }

    /// The rows (or columns) that are not in the default state, by index
    pub(crate) fn outline_map(&self, is_row: bool) -> HashMap<i32, OutlineState> {
        let mut map = HashMap::new();
        if is_row {
            for r in &self.rows {
                let state = OutlineState {
                    level: r.outline_level,
                    collapsed: r.collapsed,
                    hidden: r.hidden,
                };
                if state != OutlineState::default() {
                    map.insert(r.r, state);
                }
            }
        } else {
            for c in &self.cols {
                let state = OutlineState {
                    level: c.outline_level,
                    collapsed: c.collapsed,
                    hidden: c.hidden,
                };
                if state != OutlineState::default() {
                    for column in c.min..=c.max.min(LAST_COLUMN) {
                        map.insert(column, state);
                    }
                }
            }
        }
        map
    }

    /// Sets the state of rows (or columns) `first..first + states.len()`
    pub(crate) fn set_outline_states(&mut self, is_row: bool, first: i32, states: &[OutlineState]) {
        if is_row {
            let mut index: HashMap<i32, usize> = HashMap::new();
            for (i, r) in self.rows.iter().enumerate() {
                if r.r >= first && r.r < first + states.len() as i32 {
                    index.insert(r.r, i);
                }
            }
            for (offset, state) in states.iter().enumerate() {
                let row = first + offset as i32;
                match index.get(&row) {
                    Some(&i) => {
                        let r = &mut self.rows[i];
                        r.outline_level = state.level;
                        r.collapsed = state.collapsed;
                        r.hidden = state.hidden;
                    }
                    None => {
                        if *state != OutlineState::default() {
                            self.rows.push(Row {
                                r: row,
                                height: constants::DEFAULT_ROW_HEIGHT
                                    / constants::ROW_HEIGHT_FACTOR,
                                custom_format: false,
                                custom_height: false,
                                s: 0,
                                hidden: state.hidden,
                                outline_level: state.level,
                                collapsed: state.collapsed,
                            });
                        }
                    }
                }
            }
        } else {
            for (offset, state) in states.iter().enumerate() {
                let column = first + offset as i32;
                if !(1..=LAST_COLUMN).contains(&column) {
                    continue;
                }
                if self.get_column_outline(column) == *state {
                    continue;
                }
                let i = self.isolate_column(column);
                let c = &mut self.cols[i];
                c.outline_level = state.level;
                c.collapsed = state.collapsed;
                c.hidden = state.hidden;
            }
            self.merge_equal_columns();
        }
    }

    /// Makes sure a `Col` covers exactly `column`, and returns its position
    fn isolate_column(&mut self, column: i32) -> usize {
        let position = self
            .cols
            .iter()
            .position(|c| c.min <= column && column <= c.max);
        match position {
            Some(i) => {
                let c = self.cols[i].clone();
                let mut pieces = vec![];
                if c.min < column {
                    pieces.push(Col {
                        max: column - 1,
                        ..c.clone()
                    });
                }
                let at = pieces.len();
                pieces.push(Col {
                    min: column,
                    max: column,
                    ..c.clone()
                });
                if c.max > column {
                    pieces.push(Col {
                        min: column + 1,
                        ..c
                    });
                }
                self.cols.splice(i..=i, pieces);
                i + at
            }
            None => {
                let i = self
                    .cols
                    .iter()
                    .position(|c| c.min > column)
                    .unwrap_or(self.cols.len());
                self.cols.insert(
                    i,
                    Col {
                        min: column,
                        max: column,
                        width: constants::DEFAULT_COLUMN_WIDTH / constants::COLUMN_WIDTH_FACTOR,
                        custom_width: false,
                        hidden: false,
                        style: None,
                        outline_level: 0,
                        collapsed: false,
                    },
                );
                i
            }
        }
    }

    /// Joins neighbouring `Col`s that are the same in everything but the columns they cover
    fn merge_equal_columns(&mut self) {
        let mut merged: Vec<Col> = Vec::with_capacity(self.cols.len());
        for c in self.cols.drain(..) {
            if let Some(last) = merged.last_mut() {
                if last.max + 1 == c.min
                    && last.width == c.width
                    && last.custom_width == c.custom_width
                    && last.hidden == c.hidden
                    && last.style == c.style
                    && last.outline_level == c.outline_level
                    && last.collapsed == c.collapsed
                {
                    last.max = c.max;
                    continue;
                }
            }
            merged.push(c);
        }
        self.cols = merged;
    }
}

/// The last row or column of the sheet
pub(crate) fn last_index(is_row: bool) -> i32 {
    if is_row {
        LAST_ROW
    } else {
        LAST_COLUMN
    }
}
