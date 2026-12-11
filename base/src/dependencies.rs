//! What depends on what, for incremental recalculation.
//!
//! [`Model::evaluate`] runs every formula of the workbook. After a change to a
//! few cells most of that work gives the values the cells already hold.
//! [`Model::evaluate_changes`] runs only the formulas whose value can have
//! changed:
//!
//! * **The graph.** For every formula cell, the rectangles its formula reads,
//!   taken from the parsed formula: every reference and every range, made
//!   absolute at the cell. A formula whose inputs can't be known from its text
//!   is **volatile** and runs after every change: RAND, RANDBETWEEN,
//!   RANDARRAY, NOW, TODAY, INDIRECT, OFFSET, CELL and INFO, and any defined
//!   name, table name, call of a named function (a LAMBDA), range operator
//!   (`A1:INDEX(…)`) or spill operator (`A1#`).
//! * **The reverse index.** To find the readers of a position quickly, each
//!   rectangle is filed under the blocks of 64 rows by 16 columns it covers. A
//!   rectangle that covers more than `MAX_BLOCKS` blocks (a whole column, say)
//!   goes in a short list of big ranges that is searched on every lookup.
//! * **Dirty cells.** The changed areas, the formula cells inside them, the
//!   volatile formulas, and everything that reads any of these, transitively.
//! * **The pass.** The dirty formulas are evaluated as roots of the usual
//!   recursion. A formula cell that is not dirty counts as evaluated: reading
//!   it gives the value it holds. So the dirty cells run in dependency order,
//!   cycles among them are found as in a full pass, and nothing else runs.
//! * **Keeping it current.** The graph is built on the first incremental
//!   evaluation after a full one. Each incremental evaluation first re-reads
//!   the formula cells inside the changed areas. [`Model::evaluate`] drops the
//!   graph, since anything may have changed before it.
//! * **When it falls back to a full evaluation.** Dynamic arrays write cells
//!   other than their own, which only a full pass orders correctly: while the
//!   workbook has a dynamic array anchor, or when an array anchor (dynamic or
//!   CSE) is dirty or in a changed area, the evaluation is a full one. So is
//!   any evaluation whose pass would restart.
//!
//! The caller promises that the changed areas are all that changed since the
//! last evaluation: no row inserted, no sheet renamed, no defined name
//! changed. `UserModel` keeps that promise by looking at its diffs.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::evaluation::{CellKey, FormulaCell, KeyBuild};
use crate::expressions::parser::Node;
use crate::expressions::types::Area;
use crate::functions::Function;
use crate::model::Model;
use crate::types::{ArrayKind, Cell};

const ROW_BLOCK_BITS: i32 = 6;
const COLUMN_BLOCK_BITS: i32 = 4;
/// A rectangle covering more blocks than this is a big range
const MAX_BLOCKS: i64 = 256;
/// A changed area covering more blocks than this is looked up by scanning the
/// whole index instead of block by block
const MAX_LOOKUP_BLOCKS: i64 = 65_536;

/// A rectangle of cells on one sheet, corners included
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Rect {
    sheet: u32,
    row1: i32,
    column1: i32,
    row2: i32,
    column2: i32,
}

impl Rect {
    fn of_area(area: &Area) -> Rect {
        Rect {
            sheet: area.sheet,
            row1: area.row,
            column1: area.column,
            row2: area.row + area.height - 1,
            column2: area.column + area.width - 1,
        }
    }

    fn of_cell((sheet, row, column): CellKey) -> Rect {
        Rect {
            sheet,
            row1: row,
            column1: column,
            row2: row,
            column2: column,
        }
    }

    fn intersects(&self, other: &Rect) -> bool {
        self.sheet == other.sheet
            && self.row1 <= other.row2
            && other.row1 <= self.row2
            && self.column1 <= other.column2
            && other.column1 <= self.column2
    }

    fn contains(&self, (sheet, row, column): CellKey) -> bool {
        self.sheet == sheet
            && (self.row1..=self.row2).contains(&row)
            && (self.column1..=self.column2).contains(&column)
    }

    fn block_rows(&self) -> std::ops::RangeInclusive<i32> {
        (self.row1 >> ROW_BLOCK_BITS)..=(self.row2 >> ROW_BLOCK_BITS)
    }

    fn block_columns(&self) -> std::ops::RangeInclusive<i32> {
        (self.column1 >> COLUMN_BLOCK_BITS)..=(self.column2 >> COLUMN_BLOCK_BITS)
    }

    fn block_count(&self) -> i64 {
        let rows = (self.row2 >> ROW_BLOCK_BITS) - (self.row1 >> ROW_BLOCK_BITS) + 1;
        let columns = (self.column2 >> COLUMN_BLOCK_BITS) - (self.column1 >> COLUMN_BLOCK_BITS) + 1;
        rows as i64 * columns as i64
    }
}

/// The dependency graph of the formulas of a workbook. See the module doc.
#[derive(Default)]
pub(crate) struct Dependencies {
    /// Every formula cell and the rectangles it reads
    reads: BTreeMap<CellKey, Vec<Rect>>,
    /// The rectangles read, filed by block, with the cell that reads them
    blocks: HashMap<(u32, i32, i32), Vec<(Rect, CellKey)>, KeyBuild>,
    /// The rectangles too big to file by block, with the cell that reads them
    big: Vec<(Rect, CellKey)>,
    /// Formula cells that run after every change
    volatile: HashSet<CellKey, KeyBuild>,
    /// Anchors of CSE arrays
    cse_anchors: HashSet<CellKey, KeyBuild>,
    /// Anchors of dynamic arrays
    dynamic_anchors: HashSet<CellKey, KeyBuild>,
}

/// What [Dependencies::dirty] found
pub(crate) enum Dirty {
    /// The formula cells to evaluate
    Cells(HashSet<CellKey, KeyBuild>),
    /// Only a full evaluation is right
    Full,
}

impl Dependencies {
    /// Whether the workbook has a dynamic array anchor
    pub(crate) fn has_dynamic_arrays(&self) -> bool {
        !self.dynamic_anchors.is_empty()
    }

    fn add(&mut self, key: CellKey, cell: &Cell, node: &Node) {
        match cell {
            Cell::ArrayFormula {
                kind: ArrayKind::Dynamic,
                ..
            } => {
                self.dynamic_anchors.insert(key);
            }
            Cell::ArrayFormula {
                kind: ArrayKind::Cse,
                ..
            } => {
                self.cse_anchors.insert(key);
            }
            _ => {}
        }
        let mut rects = Vec::new();
        if collect_reads(node, key, &mut rects) {
            self.volatile.insert(key);
        }
        for rect in &rects {
            if rect.block_count() > MAX_BLOCKS {
                self.big.push((*rect, key));
            } else {
                for block_row in rect.block_rows() {
                    for block_column in rect.block_columns() {
                        self.blocks
                            .entry((rect.sheet, block_row, block_column))
                            .or_default()
                            .push((*rect, key));
                    }
                }
            }
        }
        self.reads.insert(key, rects);
    }

    fn remove(&mut self, key: CellKey) {
        let Some(rects) = self.reads.remove(&key) else {
            return;
        };
        self.volatile.remove(&key);
        self.cse_anchors.remove(&key);
        self.dynamic_anchors.remove(&key);
        for rect in &rects {
            if rect.block_count() > MAX_BLOCKS {
                self.big.retain(|(_, reader)| *reader != key);
            } else {
                for block_row in rect.block_rows() {
                    for block_column in rect.block_columns() {
                        let block = (rect.sheet, block_row, block_column);
                        if let Some(entries) = self.blocks.get_mut(&block) {
                            entries.retain(|(_, reader)| *reader != key);
                            if entries.is_empty() {
                                self.blocks.remove(&block);
                            }
                        }
                    }
                }
            }
        }
    }

    /// The formula cells inside `rect` known to the graph
    fn formula_cells_in(&self, rect: &Rect) -> Vec<CellKey> {
        self.reads
            .range((rect.sheet, rect.row1, i32::MIN)..=(rect.sheet, rect.row2, i32::MAX))
            .map(|(key, _)| *key)
            .filter(|&(_, _, column)| (rect.column1..=rect.column2).contains(&column))
            .collect()
    }

    /// Calls `f` with every formula cell that reads a position in `rect`
    fn readers_of(&self, rect: &Rect, f: &mut dyn FnMut(CellKey)) {
        if rect.block_count() > MAX_LOOKUP_BLOCKS {
            for entries in self.blocks.values() {
                for (read, reader) in entries {
                    if read.intersects(rect) {
                        f(*reader);
                    }
                }
            }
        } else {
            for block_row in rect.block_rows() {
                for block_column in rect.block_columns() {
                    if let Some(entries) = self.blocks.get(&(rect.sheet, block_row, block_column)) {
                        for (read, reader) in entries {
                            if read.intersects(rect) {
                                f(*reader);
                            }
                        }
                    }
                }
            }
        }
        for (read, reader) in &self.big {
            if read.intersects(rect) {
                f(*reader);
            }
        }
    }

    /// The formula cells to evaluate after `changed`: the formula cells in the
    /// changed areas, the volatile ones and all their readers, transitively.
    pub(crate) fn dirty(&self, changed: &[Rect]) -> Dirty {
        let mut dirty: HashSet<CellKey, KeyBuild> = HashSet::default();
        let mut queue: Vec<CellKey> = Vec::new();
        let mut visit = |key: CellKey, dirty: &mut HashSet<CellKey, KeyBuild>| {
            if dirty.insert(key) {
                queue.push(key);
            }
        };
        for rect in changed {
            for key in self.formula_cells_in(rect) {
                visit(key, &mut dirty);
            }
            self.readers_of(rect, &mut |key| visit(key, &mut dirty));
        }
        for key in &self.volatile {
            visit(*key, &mut dirty);
        }
        while let Some(key) = queue.pop() {
            self.readers_of(&Rect::of_cell(key), &mut |key| {
                if dirty.insert(key) {
                    queue.push(key);
                }
            });
        }
        if dirty
            .iter()
            .any(|key| self.cse_anchors.contains(key) || self.dynamic_anchors.contains(key))
        {
            return Dirty::Full;
        }
        Dirty::Cells(dirty)
    }
}

/// Collects the rectangles `node` reads in the cell at `key`. Returns true if
/// the formula is volatile.
fn collect_reads(node: &Node, key: CellKey, rects: &mut Vec<Rect>) -> bool {
    let (_, cell_row, cell_column) = key;
    match node {
        Node::ReferenceKind {
            sheet_index,
            absolute_row,
            absolute_column,
            row,
            column,
            ..
        } => {
            let row = if *absolute_row { *row } else { row + cell_row };
            let column = if *absolute_column {
                *column
            } else {
                column + cell_column
            };
            push_rect(rects, *sheet_index, row, column, row, column);
            false
        }
        Node::RangeKind {
            sheet_index,
            absolute_row1,
            absolute_column1,
            row1,
            column1,
            absolute_row2,
            absolute_column2,
            row2,
            column2,
            ..
        } => {
            let row1 = if *absolute_row1 {
                *row1
            } else {
                row1 + cell_row
            };
            let column1 = if *absolute_column1 {
                *column1
            } else {
                column1 + cell_column
            };
            let row2 = if *absolute_row2 {
                *row2
            } else {
                row2 + cell_row
            };
            let column2 = if *absolute_column2 {
                *column2
            } else {
                column2 + cell_column
            };
            push_rect(rects, *sheet_index, row1, column1, row2, column2);
            false
        }
        Node::FunctionKind { kind, args } => {
            let mut volatile = matches!(
                kind,
                Function::Rand
                    | Function::Randbetween
                    | Function::Randarray
                    | Function::Now
                    | Function::Today
                    | Function::Indirect
                    | Function::Offset
                    | Function::Cell
                    | Function::Info
            );
            for arg in args {
                volatile |= collect_reads(arg, key, rects);
            }
            volatile
        }
        Node::NamedFunctionKind { args, .. } => {
            for arg in args {
                collect_reads(arg, key, rects);
            }
            true
        }
        Node::LambdaCallKind { lambda, args } => {
            let mut volatile = collect_reads(lambda, key, rects);
            for arg in args {
                volatile |= collect_reads(arg, key, rects);
            }
            volatile
        }
        Node::LambdaDefKind { body, .. } => collect_reads(body, key, rects),
        Node::OpRangeKind { left, right } => {
            collect_reads(left, key, rects);
            collect_reads(right, key, rects);
            true
        }
        Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::CompareKind { left, right, .. } => {
            let volatile = collect_reads(left, key, rects);
            collect_reads(right, key, rects) || volatile
        }
        Node::UnaryKind { right: child, .. } | Node::ImplicitIntersection { child, .. } => {
            collect_reads(child, key, rects)
        }
        Node::SpillRangeOperator { child } => {
            collect_reads(child, key, rects);
            true
        }
        Node::DefinedNameKind(_) | Node::TableNameKind(_) => true,
        Node::BooleanKind(_)
        | Node::NumberKind(_)
        | Node::StringKind(_)
        | Node::ErrorKind(_)
        | Node::ParseErrorKind { .. }
        | Node::WrongReferenceKind { .. }
        | Node::WrongRangeKind { .. }
        | Node::ArrayKind(_)
        | Node::NamedVariableKind { .. }
        | Node::EmptyArgKind => false,
    }
}

fn push_rect(rects: &mut Vec<Rect>, sheet: u32, row1: i32, column1: i32, row2: i32, column2: i32) {
    let rect = Rect {
        sheet,
        row1: row1.min(row2).max(1),
        column1: column1.min(column2).max(1),
        row2: row1.max(row2).min(LAST_ROW),
        column2: column1.max(column2).min(LAST_COLUMN),
    };
    if rect.row1 <= rect.row2 && rect.column1 <= rect.column2 {
        rects.push(rect);
    }
}

impl<'a> Model<'a> {
    /// Adds the formula cell at `key`, if there is one, to the graph
    fn add_dependencies_of(&self, dependencies: &mut Dependencies, key: CellKey, cell: &Cell) {
        let (sheet, _, _) = key;
        if let Some(formula_cell) = FormulaCell::of(cell) {
            if let Some((node, _)) = self
                .parsed_formulas
                .get(sheet as usize)
                .and_then(|formulas| formulas.get(formula_cell.f as usize))
            {
                dependencies.add(key, cell, node);
            }
        }
    }

    /// Builds the dependency graph of every formula of the workbook
    pub(crate) fn build_dependencies(&self) -> Dependencies {
        let mut dependencies = Dependencies::default();
        for (sheet, worksheet) in self.workbook.worksheets.iter().enumerate() {
            if worksheet.shared_formulas.is_empty() {
                continue;
            }
            for (row, column, cell) in worksheet.sheet_data.cells() {
                self.add_dependencies_of(&mut dependencies, (sheet as u32, row, column), &cell);
            }
        }
        dependencies
    }

    /// Reads again the formula cells inside `rect`. Returns false if an array
    /// anchor was or is there.
    fn refresh_dependencies(&self, dependencies: &mut Dependencies, rect: &Rect) -> bool {
        let mut no_arrays = true;
        for key in dependencies.formula_cells_in(rect) {
            if dependencies.cse_anchors.contains(&key)
                || dependencies.dynamic_anchors.contains(&key)
            {
                no_arrays = false;
            }
            dependencies.remove(key);
        }
        let Ok(worksheet) = self.workbook.worksheet(rect.sheet) else {
            return no_arrays;
        };
        let last_row = rect.row2.min(worksheet.dimension().max_row);
        for row in rect.row1..=last_row {
            for column in worksheet.sheet_data.columns_in_row(row) {
                if column < rect.column1 || column > rect.column2 {
                    continue;
                }
                if let Some(cell) = worksheet.sheet_data.cell(row, column) {
                    if matches!(*cell, Cell::ArrayFormula { .. }) {
                        no_arrays = false;
                    }
                    self.add_dependencies_of(dependencies, (rect.sheet, row, column), &cell);
                }
            }
        }
        no_arrays
    }

    /// Evaluates the formulas that can have changed since the last evaluation,
    /// given that the cells in `changed` are all that changed: their content,
    /// not the structure of the workbook (no rows inserted, no sheets renamed,
    /// no defined names changed). Volatile functions (NOW, RAND, INDIRECT, …)
    /// are evaluated every time.
    ///
    /// Gives the same values as [Model::evaluate], which it falls back to when
    /// the workbook has dynamic arrays. The first call after [Model::evaluate]
    /// builds the dependency graph of the workbook. The model must have been
    /// evaluated with [Model::evaluate] since it was loaded.
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # use ironcalc_base::expressions::types::Area;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// model.set_user_input(0, 1, 1, "1".to_string())?;
    /// model.set_user_input(0, 1, 2, "=A1*2".to_string())?;
    /// model.evaluate();
    /// model.set_user_input(0, 1, 1, "5".to_string())?;
    /// let changed = Area { sheet: 0, row: 1, column: 1, width: 1, height: 1 };
    /// model.evaluate_changes(&[changed]);
    /// assert_eq!(model.get_formatted_cell_value(0, 1, 2)?, "10");
    /// # Ok(())
    /// # }
    /// ```
    pub fn evaluate_changes(&mut self, changed: &[Area]) {
        let mut dependencies = match self.evaluation.dependencies.take() {
            Some(dependencies) => dependencies,
            None => self.build_dependencies(),
        };
        let changed: Vec<Rect> = changed
            .iter()
            .filter(|area| area.width > 0 && area.height > 0)
            .map(Rect::of_area)
            .collect();
        let mut incremental = true;
        for rect in &changed {
            incremental &= self.refresh_dependencies(&mut dependencies, rect);
        }
        incremental &= !dependencies.has_dynamic_arrays();
        let dirty = if incremental {
            dependencies.dirty(&changed)
        } else {
            Dirty::Full
        };
        self.evaluation.dependencies = Some(dependencies);
        match dirty {
            Dirty::Cells(dirty) => {
                if self.run_incremental_pass(dirty) {
                    self.evaluation.incremental_evaluations += 1;
                    self.evaluate_conditional_formatting();
                } else {
                    self.evaluate_all();
                }
            }
            Dirty::Full => self.evaluate_all(),
        }
    }
}
