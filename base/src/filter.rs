//! Evaluating the filter of a sheet.
//!
//! A filter holds a condition for each of some columns of a range. A row below the range's
//! header row is shown when every condition lets its cell through, and hidden when one does
//! not. The conditions are Excel's (see [`FilterCriteria`]):
//!
//! * `Values`: the cell's displayed text is in the list, without regard to case. Empty cells
//!   pass if `blank`. Dates pass if they are in one of the date groups.
//! * `Custom`: one or two comparisons. Numbers compare as numbers, text as text (with the
//!   wildcards `*` and `?` for equal and not equal), numbers are smaller than text, and an
//!   empty cell is equal to the empty text and different from anything else.
//! * `Top10`: the largest or smallest n cells, or n percent of them, of the column. Cells with
//!   the same number as the last one pass too.
//! * `Dynamic`: above or below the average of the column, or a date in a period around today.
//! * `Color`: kept and written back, but every row passes.
//!
//! Applying a filter hides the rows that do not pass and shows the others, including those
//! that were hidden by hand. Editing a cell does not apply the filter again.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use chrono::{Datelike, NaiveDate};

use crate::{
    expressions::parser::parse_range,
    formatter::dates::from_excel_date,
    formatter::lexer::is_likely_date_number_format,
    model::Model,
    sort::{compare_text, compare_values, sort_value, SortValue},
    types::{
        AutoFilter, Cell, CustomFilter, DateGrouping, DynamicFilterKind, FilterCriteria,
        FilterOperator, FormulaValue,
    },
};

/// The most distinct values [Model::filter_values] lists
pub const MAX_FILTER_VALUES: usize = 10_000;

/// One value of the list in the dropdown of a filter
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterValue {
    /// The text the cells show. Cells that differ only by case are one entry, with the text of
    /// the first.
    pub text: String,
    /// How many cells show it
    pub count: u32,
}

/// The values of a column, for the list in the dropdown of its filter button
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FilterValues {
    /// The distinct displayed texts, in the order of a sort: numbers from the smallest, then
    /// text, then `FALSE` and `TRUE`, then errors. At most [MAX_FILTER_VALUES].
    pub values: Vec<FilterValue>,
    /// How many cells are empty: the entry "(Blanks)"
    pub blanks: u32,
    /// There are more distinct values than `values` holds
    pub truncated: bool,
}

/// Where a filter is: the columns and rows of its range, from 1
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FilterArea {
    pub(crate) first_column: i32,
    pub(crate) last_column: i32,
    /// The row of the buttons
    pub(crate) header_row: i32,
    pub(crate) last_row: i32,
}

impl FilterArea {
    pub(crate) fn of(filter: &AutoFilter) -> Result<FilterArea, String> {
        let (c1, r1, c2, r2) = parse_range(&filter.reference)
            .map_err(|_| format!("Invalid filter range '{}'", filter.reference))?;
        Ok(FilterArea {
            first_column: c1.min(c2),
            last_column: c1.max(c2),
            header_row: r1.min(r2),
            last_row: r1.max(r2),
        })
    }

    /// The first and last row the filter shows or hides, if it has any
    pub(crate) fn data_rows(&self) -> Option<(i32, i32)> {
        if self.last_row > self.header_row {
            Some((self.header_row + 1, self.last_row))
        } else {
            None
        }
    }
}

/// What a cell holds, as far as a filter is concerned
enum Fact<'a> {
    Blank,
    Number(f64),
    Text(&'a str),
    Boolean,
    Error,
}

fn fact_of<'a>(cell: Option<&'a Cell>, shared_strings: &'a [String]) -> Fact<'a> {
    let from_result = |v: &'a FormulaValue| match v {
        FormulaValue::Unevaluated => Fact::Blank,
        FormulaValue::Boolean(_) => Fact::Boolean,
        FormulaValue::Number(n) => Fact::Number(*n),
        FormulaValue::Text(t) => Fact::Text(t),
        FormulaValue::Error { .. } => Fact::Error,
    };
    match cell {
        None | Some(Cell::EmptyCell { .. }) => Fact::Blank,
        Some(Cell::NumberCell { v, .. }) => Fact::Number(*v),
        Some(Cell::BooleanCell { .. }) => Fact::Boolean,
        Some(Cell::ErrorCell { .. }) => Fact::Error,
        Some(Cell::SharedString { si, .. }) => match shared_strings.get(*si as usize) {
            Some(t) => Fact::Text(t),
            None => Fact::Blank,
        },
        Some(Cell::CellFormula { v, .. }) | Some(Cell::ArrayFormula { v, .. }) => from_result(v),
        Some(Cell::SpillCell { v, .. }) => match v {
            crate::types::SpillValue::Boolean(_) => Fact::Boolean,
            crate::types::SpillValue::Number(n) => Fact::Number(*n),
            crate::types::SpillValue::Text(t) => Fact::Text(t),
            crate::types::SpillValue::Error(_) => Fact::Error,
        },
    }
}

/// `*` any number of characters, `?` one, `~` quotes the next one. Case does not matter.
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    // Tokens: (is_star, is_any_one, literal)
    #[derive(Clone, Copy)]
    enum Tok {
        Star,
        One,
        Lit(char),
    }
    let mut toks = Vec::new();
    let mut i = 0;
    while i < p.len() {
        match p[i] {
            '*' => toks.push(Tok::Star),
            '?' => toks.push(Tok::One),
            '~' if i + 1 < p.len() => {
                i += 1;
                toks.push(Tok::Lit(p[i]));
            }
            c => toks.push(Tok::Lit(c)),
        }
        i += 1;
    }
    let (mut ti, mut pi) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        match toks.get(pi) {
            Some(Tok::Star) => {
                star = Some((pi, ti));
                pi += 1;
            }
            Some(Tok::One) => {
                pi += 1;
                ti += 1;
            }
            Some(Tok::Lit(c)) if *c == t[ti] => {
                pi += 1;
                ti += 1;
            }
            _ => match star {
                Some((sp, st)) => {
                    pi = sp + 1;
                    ti = st + 1;
                    star = Some((sp, st + 1));
                }
                None => return false,
            },
        }
    }
    while let Some(Tok::Star) = toks.get(pi) {
        pi += 1;
    }
    pi == toks.len()
}

fn apply_operator(operator: FilterOperator, ordering: Ordering) -> bool {
    match operator {
        FilterOperator::Equal => ordering == Ordering::Equal,
        FilterOperator::NotEqual => ordering != Ordering::Equal,
        FilterOperator::LessThan => ordering == Ordering::Less,
        FilterOperator::LessThanOrEqual => ordering != Ordering::Greater,
        FilterOperator::GreaterThan => ordering == Ordering::Greater,
        FilterOperator::GreaterThanOrEqual => ordering != Ordering::Less,
    }
}

/// One condition of a custom filter against a cell. `display` is the text of the cell.
fn custom_passes(condition: &CustomFilter, fact: &Fact, display: &str) -> bool {
    let op = condition.operator;
    let value = condition.value.as_str();
    let number = value.trim().parse::<f64>().ok();
    match fact {
        Fact::Blank => match op {
            FilterOperator::Equal => value.is_empty(),
            FilterOperator::NotEqual => !value.is_empty(),
            _ => false,
        },
        Fact::Number(n) => match number {
            Some(v) => apply_operator(op, n.total_cmp(&v)),
            // A number is smaller than any text
            None => apply_operator(op, Ordering::Less),
        },
        Fact::Text(_) | Fact::Boolean | Fact::Error => {
            if number.is_some() && matches!(fact, Fact::Text(_)) {
                // Text is bigger than any number
                return apply_operator(op, Ordering::Greater);
            }
            match op {
                FilterOperator::Equal => wildcard_match(value, display),
                FilterOperator::NotEqual => !wildcard_match(value, display),
                _ => apply_operator(op, compare_text(display, value, false)),
            }
        }
    }
}

/// The date of a serial number, and the seconds into its day
fn date_of(serial: f64) -> Option<(NaiveDate, u32)> {
    let day = serial.floor();
    let date = from_excel_date(day as i64).ok()?;
    let seconds = ((serial - day) * 86400.0).round() as u32;
    Some((date, seconds.min(86399)))
}

fn date_in_group(date: NaiveDate, seconds: u32, group: &crate::types::DateGroup) -> bool {
    if date.year() as u32 != group.year {
        return false;
    }
    let level = match group.grouping {
        DateGrouping::Year => 0,
        DateGrouping::Month => 1,
        DateGrouping::Day => 2,
        DateGrouping::Hour => 3,
        DateGrouping::Minute => 4,
        DateGrouping::Second => 5,
    };
    let checks = [
        (1, Some(date.month())),
        (2, Some(date.day())),
        (3, Some(seconds / 3600)),
        (4, Some(seconds / 60 % 60)),
        (5, Some(seconds % 60)),
    ];
    let wanted = [
        group.month,
        group.day,
        group.hour,
        group.minute,
        group.second,
    ];
    for ((at, have), want) in checks.iter().zip(wanted) {
        if level >= *at && want.is_some() && want != *have {
            return false;
        }
    }
    true
}

fn period_matches(kind: DynamicFilterKind, date: NaiveDate, today: NaiveDate) -> bool {
    use DynamicFilterKind::*;
    let days = (date - today).num_days();
    let week = |d: NaiveDate| {
        // Weeks run from Sunday
        let from_sunday = d.weekday().num_days_from_sunday() as i64;
        (d.num_days_from_ce() as i64 - from_sunday).div_euclid(7)
    };
    let month = |d: NaiveDate| d.year() as i64 * 12 + d.month0() as i64;
    let quarter = |d: NaiveDate| d.year() as i64 * 4 + (d.month0() / 3) as i64;
    match kind {
        Today => days == 0,
        Tomorrow => days == 1,
        Yesterday => days == -1,
        ThisWeek => week(date) == week(today),
        NextWeek => week(date) == week(today) + 1,
        LastWeek => week(date) == week(today) - 1,
        ThisMonth => month(date) == month(today),
        NextMonth => month(date) == month(today) + 1,
        LastMonth => month(date) == month(today) - 1,
        ThisQuarter => quarter(date) == quarter(today),
        NextQuarter => quarter(date) == quarter(today) + 1,
        LastQuarter => quarter(date) == quarter(today) - 1,
        ThisYear => date.year() == today.year(),
        NextYear => date.year() == today.year() + 1,
        LastYear => date.year() == today.year() - 1,
        YearToDate => date.year() == today.year() && date <= today,
        Quarter(n) => date.month0() / 3 + 1 == n as u32,
        Month(n) => date.month() == n as u32,
        AboveAverage | BelowAverage => false,
    }
}

/// A condition ready to look at cells: the sets and thresholds that need the whole column
struct Prepared<'a> {
    criteria: &'a FilterCriteria,
    values: HashSet<String>,
    /// For top and bottom: the number a cell must reach
    threshold: Option<f64>,
    average: f64,
    today: Option<NaiveDate>,
    /// Which styles are date formats
    date_styles: HashMap<i32, bool>,
}

impl Model<'_> {
    fn is_date_style(&self, style: i32, cache: &mut HashMap<i32, bool>) -> bool {
        *cache.entry(style).or_insert_with(|| {
            self.workbook
                .styles
                .get_style(style)
                .map(|s| is_likely_date_number_format(&s.num_fmt))
                .unwrap_or(false)
        })
    }

    fn prepare_filter<'a>(
        &self,
        sheet: u32,
        criteria: &'a FilterCriteria,
        column: i32,
        rows: (i32, i32),
    ) -> Result<Prepared<'a>, String> {
        let worksheet = self.workbook.worksheet(sheet)?;
        let mut prepared = Prepared {
            criteria,
            values: HashSet::new(),
            threshold: None,
            average: 0.0,
            today: None,
            date_styles: HashMap::new(),
        };
        match criteria {
            FilterCriteria::Values { values, .. } => {
                prepared.values = values.iter().map(|v| v.to_lowercase()).collect();
            }
            FilterCriteria::Top10 {
                top,
                percent,
                value,
            } => {
                let mut numbers: Vec<f64> = Vec::new();
                for row in rows.0..=rows.1 {
                    if let Some(cell) = worksheet.sheet_data.cell(row, column) {
                        if let Fact::Number(n) = fact_of(Some(&cell), &self.workbook.shared_strings)
                        {
                            numbers.push(n);
                        }
                    }
                }
                numbers.sort_by(|a, b| a.total_cmp(b));
                if !*top {
                    // The smallest first is the order; the largest first is the reverse
                } else {
                    numbers.reverse();
                }
                let count = if *percent {
                    ((numbers.len() as f64) * value / 100.0).floor() as usize
                } else {
                    *value as usize
                };
                let count = count.max(1).min(numbers.len());
                prepared.threshold = numbers.get(count.wrapping_sub(1)).copied();
            }
            FilterCriteria::Dynamic { kind, .. } => match kind {
                DynamicFilterKind::AboveAverage | DynamicFilterKind::BelowAverage => {
                    let (mut sum, mut n) = (0.0, 0usize);
                    for row in rows.0..=rows.1 {
                        if let Some(cell) = worksheet.sheet_data.cell(row, column) {
                            if let Fact::Number(v) =
                                fact_of(Some(&cell), &self.workbook.shared_strings)
                            {
                                sum += v;
                                n += 1;
                            }
                        }
                    }
                    prepared.average = if n > 0 { sum / n as f64 } else { 0.0 };
                }
                _ => {
                    prepared.today = crate::tz::excel_serial_for_now(&self.tz)
                        .and_then(date_of)
                        .map(|(d, _)| d);
                }
            },
            _ => {}
        }
        Ok(prepared)
    }

    /// Whether the cell at (`row`, `column`) passes
    fn cell_passes(
        &self,
        sheet: u32,
        prepared: &mut Prepared,
        row: i32,
        column: i32,
        memo: &mut HashMap<(i32, i32), bool>,
    ) -> Result<bool, String> {
        let worksheet = self.workbook.worksheet(sheet)?;
        let cell = worksheet.sheet_data.cell(row, column);
        let cell_ref = cell.as_deref();
        // A text cell passes or not by its text and its style alone
        let memo_key = match cell_ref {
            Some(Cell::SharedString { si, s }) => Some((*si, *s)),
            _ => None,
        };
        if let Some(key) = memo_key {
            if let Some(result) = memo.get(&key) {
                return Ok(*result);
            }
        }
        let fact = fact_of(cell_ref, &self.workbook.shared_strings);
        let style = cell_ref.map(|c| c.get_style()).unwrap_or(0);
        let display = || -> String {
            match &fact {
                Fact::Blank => String::new(),
                Fact::Text(t) => t.to_string(),
                _ => self
                    .get_formatted_cell_value(sheet, row, column)
                    .unwrap_or_default(),
            }
        };
        let result = match prepared.criteria {
            FilterCriteria::Values {
                blank, date_groups, ..
            } => {
                let text = display();
                if text.is_empty() {
                    *blank
                } else if prepared.values.contains(&text.to_lowercase()) {
                    true
                } else if let (Fact::Number(n), false) = (&fact, date_groups.is_empty()) {
                    self.is_date_style(style, &mut prepared.date_styles)
                        && date_of(*n)
                            .map(|(d, secs)| date_groups.iter().any(|g| date_in_group(d, secs, g)))
                            .unwrap_or(false)
                } else {
                    false
                }
            }
            FilterCriteria::Custom { first, second } => {
                let text = display();
                let a = custom_passes(first, &fact, &text);
                match second {
                    None => a,
                    Some((true, second)) => a && custom_passes(second, &fact, &text),
                    Some((false, second)) => a || custom_passes(second, &fact, &text),
                }
            }
            FilterCriteria::Top10 { top, .. } => match (&fact, prepared.threshold) {
                (Fact::Number(n), Some(t)) => {
                    if *top {
                        *n >= t
                    } else {
                        *n <= t
                    }
                }
                _ => false,
            },
            FilterCriteria::Dynamic { kind, .. } => match (&fact, kind) {
                (Fact::Number(n), DynamicFilterKind::AboveAverage) => *n > prepared.average,
                (Fact::Number(n), DynamicFilterKind::BelowAverage) => *n < prepared.average,
                (Fact::Number(n), kind) => match (prepared.today, date_of(*n)) {
                    (Some(today), Some((date, _))) => {
                        self.is_date_style(style, &mut prepared.date_styles)
                            && period_matches(*kind, date, today)
                    }
                    _ => false,
                },
                _ => false,
            },
            FilterCriteria::Color { .. } => true,
        };
        if let Some(key) = memo_key {
            memo.insert(key, result);
        }
        Ok(result)
    }

    /// For each row below the header of `filter`, whether it passes the conditions of every
    /// column, leaving out the column `skip` (its `column_id`) if given.
    pub(crate) fn evaluate_filter(
        &self,
        sheet: u32,
        filter: &AutoFilter,
        skip: Option<u32>,
    ) -> Result<Vec<bool>, String> {
        let area = FilterArea::of(filter)?;
        let Some((first, last)) = area.data_rows() else {
            return Ok(vec![]);
        };
        let mut pass = vec![true; (last - first + 1) as usize];
        for column in &filter.columns {
            if Some(column.column_id) == skip {
                continue;
            }
            let Some(criteria) = &column.criteria else {
                continue;
            };
            let sheet_column = area.first_column + column.column_id as i32;
            if sheet_column > area.last_column {
                continue;
            }
            let mut prepared = self.prepare_filter(sheet, criteria, sheet_column, (first, last))?;
            let mut memo = HashMap::new();
            for (i, row) in (first..=last).enumerate() {
                if pass[i] {
                    pass[i] =
                        self.cell_passes(sheet, &mut prepared, row, sheet_column, &mut memo)?;
                }
            }
        }
        Ok(pass)
    }

    /// The values of `column` (counted from 1 in the sheet) for the list in the dropdown of
    /// its filter button: the rows that pass the conditions of the other columns, as Excel's
    /// dropdown lists them.
    pub fn filter_values(&self, sheet: u32, column: i32) -> Result<FilterValues, String> {
        let worksheet = self.workbook.worksheet(sheet)?;
        let filter = worksheet
            .auto_filter
            .as_ref()
            .ok_or("The sheet has no filter")?;
        let area = FilterArea::of(filter)?;
        if column < area.first_column || column > area.last_column {
            return Err(format!("Column {column} is not in the filter"));
        }
        let Some((first, last)) = area.data_rows() else {
            return Ok(FilterValues::default());
        };
        let pass =
            self.evaluate_filter(sheet, filter, Some((column - area.first_column) as u32))?;
        struct Entry {
            text: String,
            count: u32,
            value: SortValue,
        }
        let mut entries: Vec<Entry> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        let mut blanks = 0u32;
        let mut truncated = false;
        // Cells of a column are mostly equal: the text of a text cell is looked up once
        let mut text_cache: HashMap<(i32, i32), usize> = HashMap::new();
        for (i, row) in (first..=last).enumerate() {
            if !pass[i] {
                continue;
            }
            let cell = worksheet.sheet_data.cell(row, column);
            let cell = cell.as_deref();
            if let Some(Cell::SharedString { si, s }) = cell {
                if let Some(&entry) = text_cache.get(&(*si, *s)) {
                    entries[entry].count += 1;
                    continue;
                }
            }
            let text = match fact_of(cell, &self.workbook.shared_strings) {
                Fact::Blank => String::new(),
                Fact::Text(t) => t.to_string(),
                _ => self.get_formatted_cell_value(sheet, row, column)?,
            };
            if text.is_empty() {
                blanks += 1;
                continue;
            }
            let key = text.to_lowercase();
            let entry = match index.get(&key) {
                Some(&e) => e,
                None => {
                    if entries.len() >= MAX_FILTER_VALUES {
                        truncated = true;
                        continue;
                    }
                    entries.push(Entry {
                        text,
                        count: 0,
                        value: sort_value(cell, &self.workbook.shared_strings),
                    });
                    index.insert(key, entries.len() - 1);
                    entries.len() - 1
                }
            };
            entries[entry].count += 1;
            if let Some(Cell::SharedString { si, s }) = cell {
                text_cache.insert((*si, *s), entry);
            }
        }
        entries.sort_by(|a, b| compare_values(&a.value, &b.value, false, false));
        Ok(FilterValues {
            values: entries
                .into_iter()
                .map(|e| FilterValue {
                    text: e.text,
                    count: e.count,
                })
                .collect(),
            blanks,
            truncated,
        })
    }
}
