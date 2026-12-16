//! Sorting the rows of a range of cells, as Excel does.
//!
//! The order of the values, ascending: numbers (dates are numbers) from the smallest, then
//! text, then `FALSE` and `TRUE`, then errors. Empty cells come last in both directions.
//! Descending reverses all of that except the empty cells. Rows with equal keys keep
//! their order. Text compares by the collation described at [`compare_text`].
//!
//! The sort is a permutation of the rows of the range. The cells move whole, with their
//! style, and a formula moves as a copy does: formulas are stored relative to their cell, so
//! the references of `=B2*C2` that moved from row 2 to row 5 read row 5, and an absolute
//! reference is the same where it goes. A reference to another row of the sorted range
//! reads another cell after the sort, as in Excel.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::{
    constants::{LAST_COLUMN, LAST_ROW},
    expressions::types::Area,
    model::Model,
    types::{Cell, FormulaValue},
};

/// The most levels a sort has
pub const MAX_SORT_KEYS: usize = 64;

/// Why a sort of merged cells is refused, in Excel's words
pub const SORT_MERGED_CELLS_ERROR: &str =
    "To do this, all the merged cells need to be the same size.";
/// Why a sort of part of an array formula is refused, in Excel's words
pub const SORT_ARRAY_ERROR: &str = "You can't change part of an array.";

/// A level of a sort: a column and a direction
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortKey {
    /// The column, counted from 1 in the sheet (not in the range). It must be inside the range.
    pub column: i32,
    /// Largest first, `Z` to `A`
    pub descending: bool,
}

/// How a sort reads its range
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SortOptions {
    /// The first row of the range is a header: it stays where it is and is not sorted
    pub has_header: bool,
    /// "a" is before "A" and not equal to it
    pub case_sensitive: bool,
}

// ---------------------------------------------------------------------------------------------
// The values of a key
// ---------------------------------------------------------------------------------------------

/// A letter of a text, with what makes it differ from its base letter
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Element {
    /// The class of the character in the high bits and its base letter, digit or code
    /// below: spaces, then punctuation and symbols, then digits, then letters
    primary: u32,
    /// 0 for a plain letter, the accented letter for a letter with an accent
    accent: u32,
    /// An upper case letter
    upper: bool,
}

#[derive(Debug, Clone)]
pub(crate) enum SortValue {
    Blank,
    Number(f64),
    Text(Vec<Element>),
    Boolean(bool),
    Error,
}

impl SortValue {
    fn rank(&self) -> u8 {
        match self {
            SortValue::Number(_) => 0,
            SortValue::Text(_) => 1,
            SortValue::Boolean(_) => 2,
            SortValue::Error => 3,
            SortValue::Blank => 4,
        }
    }
}

const CLASS_SPACE: u32 = 1 << 24;
const CLASS_SYMBOL: u32 = 2 << 24;
const CLASS_DIGIT: u32 = 3 << 24;
const CLASS_LETTER: u32 = 4 << 24;

/// Letters with accents and the plain letter each one is sorted with
const FOLDS: &[(char, &str)] = &[
    ('a', "àáâãäåāăą"),
    ('c', "çćĉċč"),
    ('d', "ďđ"),
    ('e', "èéêëēĕėęě"),
    ('g', "ĝğġģ"),
    ('h', "ĥħ"),
    ('i', "ìíîïĩīĭįı"),
    ('j', "ĵ"),
    ('k', "ķ"),
    ('l', "ĺļľŀł"),
    ('n', "ñńņňŉ"),
    ('o', "òóôõöøōŏő"),
    ('r', "ŕŗř"),
    ('s', "śŝşš"),
    ('t', "ţťŧ"),
    ('u', "ùúûüũūŭůűų"),
    ('w', "ŵ"),
    ('y', "ýÿŷ"),
    ('z', "źżž"),
];

/// Letters that sort as two: `ß` as `ss`, `æ` as `ae`, `œ` as `oe`
const EXPANSIONS: &[(char, &str)] = &[('ß', "ss"), ('æ', "ae"), ('œ', "oe")];

fn fold_table() -> &'static HashMap<char, char> {
    static TABLE: OnceLock<HashMap<char, char>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = HashMap::new();
        for (base, variants) in FOLDS {
            for variant in variants.chars() {
                table.insert(variant, *base);
            }
        }
        table
    })
}

fn push_letter(base: char, accent: u32, upper: bool, out: &mut Vec<Element>) {
    out.push(Element {
        primary: CLASS_LETTER | base as u32,
        accent,
        upper,
    });
}

/// The elements a text compares by: one for each letter, two for `ß`, `æ` and `œ`
fn elements(text: &str) -> Vec<Element> {
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() {
            if c.is_ascii_alphabetic() {
                push_letter(c.to_ascii_lowercase(), 0, c.is_ascii_uppercase(), &mut out);
            } else if c.is_ascii_digit() {
                out.push(Element {
                    primary: CLASS_DIGIT | (c as u32 - '0' as u32),
                    accent: 0,
                    upper: false,
                });
            } else if c.is_ascii_whitespace() {
                out.push(Element {
                    primary: CLASS_SPACE | c as u32,
                    accent: 0,
                    upper: false,
                });
            } else {
                out.push(Element {
                    primary: CLASS_SYMBOL | c as u32,
                    accent: 0,
                    upper: false,
                });
            }
            continue;
        }
        let upper = c.is_uppercase();
        let lower = c.to_lowercase().next().unwrap_or(c);
        if let Some((_, expansion)) = EXPANSIONS.iter().find(|(e, _)| *e == lower) {
            for letter in expansion.chars() {
                push_letter(letter, lower as u32, upper, &mut out);
            }
        } else if let Some(base) = fold_table().get(&lower) {
            push_letter(*base, lower as u32, upper, &mut out);
        } else if c.is_alphabetic() {
            push_letter(lower, 0, upper, &mut out);
        } else if c.is_whitespace() {
            out.push(Element {
                primary: CLASS_SPACE | c as u32,
                accent: 0,
                upper: false,
            });
        } else if c.is_numeric() {
            out.push(Element {
                primary: CLASS_DIGIT | 0x100 | (c as u32 & 0xff),
                accent: 0,
                upper: false,
            });
        } else {
            out.push(Element {
                primary: CLASS_SYMBOL | c as u32,
                accent: 0,
                upper: false,
            });
        }
    }
    out
}

/// Compares two texts the way a spreadsheet sorts them.
///
/// * First by their letters alone: `ä` is an `a`, `ß` is `ss`, `é` is an `e`, and case is
///   ignored. Spaces and punctuation come before digits, and digits before letters.
/// * Then by accents: `a` before `ä`, and `ss` before `ß`.
/// * Then, only if `case_sensitive`, by case: `a` before `A`.
///
/// This is the order of the root locale of the Unicode collation, which is also the order of
/// German: in German `ä` sorts with `a`, not after `z` as in Swedish.
pub fn compare_text(left: &str, right: &str, case_sensitive: bool) -> Ordering {
    compare_elements(&elements(left), &elements(right), case_sensitive)
}

fn compare_elements(left: &[Element], right: &[Element], case_sensitive: bool) -> Ordering {
    left.iter()
        .map(|e| e.primary)
        .cmp(right.iter().map(|e| e.primary))
        .then_with(|| {
            left.iter()
                .map(|e| e.accent)
                .cmp(right.iter().map(|e| e.accent))
        })
        .then_with(|| {
            if case_sensitive {
                left.iter()
                    .map(|e| e.upper)
                    .cmp(right.iter().map(|e| e.upper))
            } else {
                Ordering::Equal
            }
        })
}

pub(crate) fn compare_values(
    left: &SortValue,
    right: &SortValue,
    descending: bool,
    case: bool,
) -> Ordering {
    // Empty cells are last in both directions
    match (left, right) {
        (SortValue::Blank, SortValue::Blank) => return Ordering::Equal,
        (SortValue::Blank, _) => return Ordering::Greater,
        (_, SortValue::Blank) => return Ordering::Less,
        _ => {}
    }
    let ascending = left
        .rank()
        .cmp(&right.rank())
        .then_with(|| match (left, right) {
            (SortValue::Number(a), SortValue::Number(b)) => a.total_cmp(b),
            (SortValue::Text(a), SortValue::Text(b)) => compare_elements(a, b, case),
            (SortValue::Boolean(a), SortValue::Boolean(b)) => a.cmp(b),
            _ => Ordering::Equal,
        });
    if descending {
        ascending.reverse()
    } else {
        ascending
    }
}

pub(crate) fn sort_value(cell: Option<&Cell>, shared_strings: &[String]) -> SortValue {
    let from_result = |v: &FormulaValue| match v {
        FormulaValue::Unevaluated => SortValue::Blank,
        FormulaValue::Boolean(b) => SortValue::Boolean(*b),
        FormulaValue::Number(n) => SortValue::Number(*n),
        FormulaValue::Text(t) => SortValue::Text(elements(t)),
        FormulaValue::Error { .. } => SortValue::Error,
    };
    match cell {
        None | Some(Cell::EmptyCell { .. }) => SortValue::Blank,
        Some(Cell::NumberCell { v, .. }) => SortValue::Number(*v),
        Some(Cell::BooleanCell { v, .. }) => SortValue::Boolean(*v),
        Some(Cell::ErrorCell { .. }) => SortValue::Error,
        Some(Cell::SharedString { si, .. }) => match shared_strings.get(*si as usize) {
            Some(text) => SortValue::Text(elements(text)),
            None => SortValue::Blank,
        },
        Some(Cell::CellFormula { v, .. }) | Some(Cell::ArrayFormula { v, .. }) => from_result(v),
        Some(Cell::SpillCell { v, .. }) => match v {
            crate::types::SpillValue::Boolean(b) => SortValue::Boolean(*b),
            crate::types::SpillValue::Number(n) => SortValue::Number(*n),
            crate::types::SpillValue::Text(t) => SortValue::Text(elements(t)),
            crate::types::SpillValue::Error(_) => SortValue::Error,
        },
    }
}

/// The rows a sort of `range` moves
pub(crate) struct SortPlan {
    /// The first row that is sorted: the first row of the range, or the one after the header
    pub(crate) first_row: i32,
    /// `source_of[i]` is the row, counted from `first_row`, whose cells go to `first_row + i`
    pub(crate) source_of: Vec<u32>,
}

impl SortPlan {
    pub(crate) fn is_identity(&self) -> bool {
        self.source_of
            .iter()
            .enumerate()
            .all(|(i, s)| *s as usize == i)
    }
}

impl Model<'_> {
    /// Works out the permutation of the rows of `range` that sorts them by `keys`, and checks
    /// that the range can be sorted.
    pub(crate) fn plan_sort(
        &self,
        sheet: u32,
        range: &Area,
        keys: &[SortKey],
        options: &SortOptions,
    ) -> Result<SortPlan, String> {
        let worksheet = self.workbook.worksheet(sheet)?;
        let Area {
            row,
            column,
            width,
            height,
            ..
        } = *range;
        if row < 1
            || column < 1
            || width < 1
            || height < 1
            || row
                .checked_add(height - 1)
                .is_none_or(|last| last > LAST_ROW)
            || column
                .checked_add(width - 1)
                .is_none_or(|last| last > LAST_COLUMN)
        {
            return Err("Invalid range".to_string());
        }
        if range.sheet != sheet {
            return Err("The range is on another sheet".to_string());
        }
        if keys.is_empty() {
            return Err("A sort needs at least one column".to_string());
        }
        if keys.len() > MAX_SORT_KEYS {
            return Err(format!("A sort has at most {MAX_SORT_KEYS} levels"));
        }
        let last_column = column + width - 1;
        for key in keys {
            if key.column < column || key.column > last_column {
                return Err(format!("Column {} is not in the range", key.column));
            }
        }
        let first_row = if options.has_header { row + 1 } else { row };
        let last_row = row + height - 1;
        if last_row < first_row {
            return Ok(SortPlan {
                first_row,
                source_of: vec![],
            });
        }
        let count = (last_row - first_row + 1) as usize;

        // The rows that are hidden stay where they are, and the visible rows are sorted
        // among the visible places
        let mut movable: Vec<u32> = Vec::with_capacity(count);
        let hidden = worksheet.hidden_row_runs(first_row, last_row);
        let mut next_run = 0;
        for r in first_row..=last_row {
            while next_run < hidden.len() && hidden[next_run].1 < r {
                next_run += 1;
            }
            let is_hidden = next_run < hidden.len() && hidden[next_run].0 <= r;
            if !is_hidden {
                movable.push((r - first_row) as u32);
            }
        }

        // Part of an array formula cannot move
        let sheet_data = &worksheet.sheet_data;
        for &offset in &movable {
            let r = first_row + offset as i32;
            if sheet_data
                .numbers_in_row_between(r, column, last_column)
                .is_some()
            {
                continue;
            }
            for (_, cell) in sheet_data.cells_in_row_between(r, column, last_column) {
                let is_array = match &*cell {
                    Cell::SpillCell { .. } => true,
                    Cell::ArrayFormula { r, .. } => *r != (1, 1),
                    _ => false,
                };
                if is_array {
                    return Err(SORT_ARRAY_ERROR.to_string());
                }
            }
        }

        // Merged cells: every row that moves must have the same ones, a row tall, inside
        // the range, so that each row fits every place
        let mut layout: Option<Vec<(i32, i32)>> = None;
        let mut touching: Vec<&crate::types::MergedCell> = Vec::new();
        for merged in &worksheet.merged_cells {
            if merged.intersects(first_row, column, width, last_row - first_row + 1) {
                touching.push(merged);
            }
        }
        if !touching.is_empty() {
            let mut by_row: HashMap<i32, Vec<(i32, i32)>> = HashMap::new();
            for merged in &touching {
                if merged.height != 1
                    || merged.column < column
                    || merged.last_column() > last_column
                    || merged.row < first_row
                    || merged.row > last_row
                {
                    return Err(SORT_MERGED_CELLS_ERROR.to_string());
                }
                by_row
                    .entry(merged.row)
                    .or_default()
                    .push((merged.column, merged.width));
            }
            for &offset in &movable {
                let mut row_layout = by_row
                    .remove(&(first_row + offset as i32))
                    .unwrap_or_default();
                row_layout.sort_unstable();
                match &layout {
                    None => layout = Some(row_layout),
                    Some(first) if *first == row_layout => {}
                    Some(_) => return Err(SORT_MERGED_CELLS_ERROR.to_string()),
                }
            }
        }

        // The values of the keys
        let mut columns_of_values: Vec<Vec<SortValue>> = Vec::with_capacity(keys.len());
        for key in keys {
            let mut values = Vec::with_capacity(movable.len());
            for &offset in &movable {
                let cell = sheet_data.cell(first_row + offset as i32, key.column);
                values.push(sort_value(cell.as_deref(), &self.workbook.shared_strings));
            }
            columns_of_values.push(values);
        }
        let mut order: Vec<u32> = (0..movable.len() as u32).collect();
        order.sort_by(|&a, &b| {
            for (key, values) in keys.iter().zip(&columns_of_values) {
                let ordering = compare_values(
                    &values[a as usize],
                    &values[b as usize],
                    key.descending,
                    options.case_sensitive,
                );
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
            Ordering::Equal
        });
        let mut source_of: Vec<u32> = (0..count as u32).collect();
        for (place, &sorted) in order.iter().enumerate() {
            source_of[movable[place] as usize] = movable[sorted as usize];
        }
        Ok(SortPlan {
            first_row,
            source_of,
        })
    }

    /// Moves the cells of the columns `column..column + width` of the rows
    /// `first_row..first_row + source_of.len()`: the cells of row `first_row + source_of[i]`
    /// go to row `first_row + i`. With `undo` they go back.
    ///
    /// Links move with their cells. Row heights, row styles and rules do not.
    pub(crate) fn apply_row_permutation(
        &mut self,
        sheet: u32,
        first_row: i32,
        column: i32,
        width: i32,
        source_of: &[u32],
        undo: bool,
    ) -> Result<(), String> {
        let inverse;
        let source_of = if undo {
            let mut v = vec![0u32; source_of.len()];
            for (dest, &source) in source_of.iter().enumerate() {
                v[source as usize] = dest as u32;
            }
            inverse = v;
            &inverse[..]
        } else {
            source_of
        };
        let last_column = column + width - 1;
        let worksheet = self.workbook.worksheet_mut(sheet)?;

        // Take the rows that change apart: what stays outside the columns, and what moves
        let moving: Vec<usize> = (0..source_of.len())
            .filter(|&i| source_of[i] as usize != i)
            .collect();
        type Cells = Vec<(i32, Cell)>;
        let mut outside: HashMap<usize, Cells> = HashMap::with_capacity(moving.len());
        let mut inside: HashMap<usize, Cells> = HashMap::with_capacity(moving.len());
        for &i in &moving {
            let row = first_row + i as i32;
            let mut stays = Vec::new();
            let mut goes = Vec::new();
            for (c, cell) in worksheet.sheet_data.cells_in_row(row) {
                if c >= column && c <= last_column {
                    goes.push((c, cell.into_owned()));
                } else {
                    stays.push((c, cell.into_owned()));
                }
            }
            outside.insert(i, stays);
            inside.insert(i, goes);
        }
        for &i in &moving {
            let row = first_row + i as i32;
            let mut cells = outside.remove(&i).unwrap_or_default();
            let moved = inside.remove(&(source_of[i] as usize)).unwrap_or_default();
            // The row is rebuilt from its cells left of the columns, the moved ones and the
            // cells to the right of them; `set_row` sorts them if that is needed
            cells.extend(moved);
            if cells.is_empty() {
                worksheet.sheet_data.remove_row(row);
            } else {
                worksheet.sheet_data.set_row(row, cells);
            }
        }

        // Links follow their cells
        if !worksheet.links.is_empty() {
            let mut destination_of = HashMap::with_capacity(moving.len());
            for &i in &moving {
                destination_of.insert(first_row + source_of[i] as i32, first_row + i as i32);
            }
            let links = std::mem::take(&mut worksheet.links);
            worksheet.links = links
                .into_iter()
                .map(|((row, c), link)| {
                    if c >= column && c <= last_column {
                        if let Some(dest) = destination_of.get(&row) {
                            return ((*dest, c), link);
                        }
                    }
                    ((row, c), link)
                })
                .collect();
        }
        Ok(())
    }
}
