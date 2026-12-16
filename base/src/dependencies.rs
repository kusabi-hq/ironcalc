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
//! * **Keeping it current.** The first incremental evaluation is a full one
//!   that builds the graph, which has to describe the workbook from before a
//!   change. Each incremental evaluation first re-reads the formula cells
//!   inside the changed areas. [`Model::evaluate`] builds the graph again
//!   once there is one, since anything may have changed before it.
//! * **Dynamic arrays.** An anchor reads its own area, so that typing into it
//!   blocks it, and its readers are the readers of any cell of its area. A
//!   blocked anchor (`#SPILL!`) does not know the area it wants and runs after
//!   every change. When an anchor's area grows, the readers of the new cells
//!   run in another pass. In a pass, a spill cell whose anchor is dirty runs
//!   the anchor first.
//! * **When it falls back to a full evaluation.** When a CSE array anchor is
//!   dirty or in a changed area, when a pass would restart (two arrays
//!   competing for cells), or after `MAX_PASSES` passes.
//!
//! The caller promises that the changed areas are all that changed since the
//! last evaluation: no row inserted, no sheet renamed, no defined name
//! changed. `UserModel` keeps that promise by looking at its diffs.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::evaluation::{CellKey, FormulaCell, KeyBuild};
use crate::expressions::parser::Node;
use crate::expressions::token::Error;
use crate::expressions::types::Area;
use crate::functions::Function;
use crate::model::Model;
use crate::types::{ArrayKind, Cell, FormulaValue};

const ROW_BLOCK_BITS: i32 = 6;
const COLUMN_BLOCK_BITS: i32 = 4;
/// A rectangle covering more blocks than this is a big range
const MAX_BLOCKS: i64 = 256;
/// A changed area covering more blocks than this is looked up by scanning the
/// whole index instead of block by block
const MAX_LOOKUP_BLOCKS: i64 = 65_536;
/// Passes of an incremental evaluation before it gives up for a full one
const MAX_PASSES: usize = 8;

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

/// A block of the reverse index: sheet, row / 64, column / 16
type Block = (u32, i32, i32);

/// The dependency graph of the formulas of a workbook. See the module doc.
#[derive(Default)]
pub(crate) struct Dependencies {
    /// Every formula cell and the rectangles it reads
    reads: BTreeMap<CellKey, Vec<Rect>>,
    /// The rectangles read, filed by block, with the cell that reads them
    blocks: HashMap<Block, Vec<(Rect, CellKey)>, KeyBuild>,
    /// The rectangles too big to file by block, with the cell that reads them
    big: Vec<(Rect, CellKey)>,
    /// Formula cells that run after every change
    volatile: HashSet<CellKey, KeyBuild>,
    /// Anchors of CSE arrays
    cse_anchors: HashSet<CellKey, KeyBuild>,
    /// Anchors of dynamic arrays and the area they spill into
    dynamic_anchors: HashMap<CellKey, Rect, KeyBuild>,
}

/// What [Dependencies::dirty] found
pub(crate) enum Dirty {
    /// The formula cells to evaluate
    Cells(HashSet<CellKey, KeyBuild>),
    /// Only a full evaluation is right
    Full,
}

impl Dependencies {
    fn add(&mut self, key: CellKey, cell: &Cell, node: &Node) {
        let mut rects = Vec::new();
        let mut volatile = collect_reads(node, key, &mut rects);
        match cell {
            Cell::ArrayFormula {
                kind: ArrayKind::Dynamic,
                r: (width, height),
                v,
                ..
            } => {
                let (sheet, row, column) = key;
                let area = Rect {
                    sheet,
                    row1: row,
                    column1: column,
                    row2: row + height - 1,
                    column2: column + width - 1,
                };
                self.dynamic_anchors.insert(key, area);
                // What is typed into its area blocks the array: it reads it
                rects.push(area);
                // A blocked array does not know the area it wants: it runs
                // after every change
                volatile |= matches!(
                    v,
                    FormulaValue::Error {
                        ei: Error::SPILL,
                        ..
                    }
                );
            }
            Cell::ArrayFormula {
                kind: ArrayKind::Cse,
                ..
            } => {
                self.cse_anchors.insert(key);
            }
            _ => {}
        }
        if volatile {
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
            // The readers of a dynamic array read any cell of its area
            let rect = match self.dynamic_anchors.get(&key) {
                Some(area) => *area,
                None => Rect::of_cell(key),
            };
            self.readers_of(&rect, &mut |key| {
                if dirty.insert(key) {
                    queue.push(key);
                }
            });
        }
        if dirty.iter().any(|key| self.cse_anchors.contains(key)) {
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

    /// Evaluates everything and builds the dependency graph if there is none,
    /// so that the next change can be evaluated incrementally
    pub(crate) fn evaluate_all_with_dependencies(&mut self) {
        self.evaluate();
        if self.evaluation.dependencies.is_none() {
            self.evaluation.dependencies = Some(self.build_dependencies());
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

    /// Reads again the formula cells inside `rect`. Returns false if a CSE
    /// array anchor was or is there. Adds to `seeds` the areas of the dynamic
    /// arrays that were there: their readers have to run again.
    fn refresh_dependencies(
        &self,
        dependencies: &mut Dependencies,
        rect: &Rect,
        seeds: &mut Vec<Rect>,
    ) -> bool {
        let mut no_cse = true;
        for key in dependencies.formula_cells_in(rect) {
            if dependencies.cse_anchors.contains(&key) {
                no_cse = false;
            }
            if let Some(area) = dependencies.dynamic_anchors.get(&key) {
                seeds.push(*area);
            }
            dependencies.remove(key);
        }
        let Ok(worksheet) = self.workbook.worksheet(rect.sheet) else {
            return no_cse;
        };
        // The dimension of a sheet walks all its cells: only worth it for a
        // tall area
        let last_row = if rect.row2 - rect.row1 > 1024 {
            rect.row2.min(worksheet.dimension().max_row)
        } else {
            rect.row2
        };
        for row in rect.row1..=last_row {
            for column in worksheet.sheet_data.columns_in_row(row) {
                if column < rect.column1 || column > rect.column2 {
                    continue;
                }
                if let Some(cell) = worksheet.sheet_data.cell(row, column) {
                    if matches!(
                        *cell,
                        Cell::ArrayFormula {
                            kind: ArrayKind::Cse,
                            ..
                        }
                    ) {
                        no_cse = false;
                    }
                    self.add_dependencies_of(dependencies, (rect.sheet, row, column), &cell);
                }
            }
        }
        no_cse
    }

    /// Reads again the dynamic array anchors among `keys`, whose area may have
    /// changed in an evaluation. Returns the parts of their areas that grew.
    fn refresh_dynamic_anchors(
        &self,
        dependencies: &mut Dependencies,
        keys: &[CellKey],
    ) -> Vec<Rect> {
        let mut grown = Vec::new();
        for &key in keys {
            let Some(old) = dependencies.dynamic_anchors.get(&key).copied() else {
                continue;
            };
            let (sheet, row, column) = key;
            let Some(cell) = self.fetch_cell(crate::expressions::types::CellReferenceIndex {
                sheet,
                row,
                column,
            }) else {
                continue;
            };
            dependencies.remove(key);
            self.add_dependencies_of(dependencies, key, &cell);
            if let Some(new) = dependencies.dynamic_anchors.get(&key) {
                if new.row2 > old.row2 || new.column2 > old.column2 {
                    grown.push(*new);
                }
            }
        }
        grown
    }

    /// Evaluates the formulas that can have changed since the last evaluation,
    /// given that the cells in `changed` are all that changed: their content,
    /// not the structure of the workbook (no rows inserted, no sheets renamed,
    /// no defined names changed). Volatile functions (NOW, RAND, INDIRECT, …)
    /// are evaluated every time.
    ///
    /// Gives the same values as [Model::evaluate], which it falls back to when
    /// a CSE array is involved. The first call evaluates everything and builds
    /// the dependency graph of the workbook; after that, [Model::evaluate]
    /// keeps the graph up to date.
    ///
    /// Returns true if the evaluation was incremental, false if it evaluated everything.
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
    /// // The first call evaluates everything and builds the dependency graph
    /// assert!(!model.evaluate_changes(&[]));
    /// model.set_user_input(0, 1, 1, "5".to_string())?;
    /// let changed = Area { sheet: 0, row: 1, column: 1, width: 1, height: 1 };
    /// assert!(model.evaluate_changes(&[changed]));
    /// assert_eq!(model.get_formatted_cell_value(0, 1, 2)?, "10");
    /// # Ok(())
    /// # }
    /// ```
    pub fn evaluate_changes(&mut self, changed: &[Area]) -> bool {
        let Some(mut dependencies) = self.evaluation.dependencies.take() else {
            // The graph has to be from before the change: what a dynamic array
            // spilled into is gone once a cell of it is typed over.
            self.evaluate_all();
            self.evaluation.dependencies = Some(self.build_dependencies());
            return false;
        };
        let changed_areas: Vec<Area> = changed
            .iter()
            .map(|a| Area {
                sheet: a.sheet,
                row: a.row,
                column: a.column,
                width: a.width,
                height: a.height,
            })
            .collect();
        let changed: Vec<Rect> = changed
            .iter()
            .filter(|area| area.width > 0 && area.height > 0)
            .map(Rect::of_area)
            .collect();
        let mut seeds = changed.clone();
        // Everything that changed, for the conditional formats
        let mut touched: Vec<Area> = changed_areas;
        let mut touched_all = false;
        let mut incremental = true;
        for rect in &changed {
            incremental &= self.refresh_dependencies(&mut dependencies, rect, &mut seeds);
        }
        // A dynamic array that grows writes cells whose readers did not run:
        // they run in another pass, and so on while arrays grow.
        let mut passes = 0;
        while incremental && !seeds.is_empty() {
            passes += 1;
            let dirty = match dependencies.dirty(&seeds) {
                Dirty::Cells(dirty) if passes <= MAX_PASSES => dirty,
                _ => {
                    incremental = false;
                    break;
                }
            };
            let anchors: Vec<CellKey> = dirty
                .iter()
                .filter(|key| dependencies.dynamic_anchors.contains_key(key))
                .copied()
                .collect();
            touched.extend(dirty.iter().map(|&(sheet, row, column)| Area {
                sheet,
                row,
                column,
                width: 1,
                height: 1,
            }));
            if !self.run_incremental_pass(dirty) {
                incremental = false;
                break;
            }
            seeds = self.refresh_dynamic_anchors(&mut dependencies, &anchors);
            // What a dynamic array spilled is not in the dirty set
            if !anchors.is_empty() {
                touched.clear();
                touched_all = true;
            }
        }
        if incremental {
            self.evaluation.dependencies = Some(dependencies);
            self.refresh_conditional_formatting(if touched_all { None } else { Some(&touched) });
            return true;
        }
        self.evaluate_all();
        // The full evaluation may have moved any dynamic array
        let anchors: Vec<CellKey> = dependencies.dynamic_anchors.keys().copied().collect();
        self.refresh_dynamic_anchors(&mut dependencies, &anchors);
        self.evaluation.dependencies = Some(dependencies);
        false
    }
}
