//! Conditional formatting evaluation that does not grow with the cells.
//!
//! Evaluating a rule keeps what it needs to tell a cell its result: the aggregates of the range
//! (minimum and maximum, average, the rank threshold, the counts of values) and the numbers its
//! formulas gave. The result of one cell is computed when the cell is asked for, by
//! [Model::get_extended_style_for_cell]. A change recomputes the aggregates of the rules whose
//! ranges it touches, and of those that read other cells.

use std::collections::{HashMap, HashSet};

use crate::{
    calc_result::CalcResult,
    cell::CellValue,
    cf_types::{
        CfCellResult, CfRule, Cfvo, ConditionalFormatting, Icon, IconThreshold, PeriodType,
        TextOperator, ValueOperator,
    },
    conditional_formatting::{
        cell_value_key, compute_icon_index, interpolate_color, parse_cf_date_bound, parse_sqref,
    },
    expressions::types::{Area, CellReferenceIndex, CellReferenceRC},
    formatter::dates::{date_to_serial_number, from_excel_date},
    types::{Cell, CellType, Color},
    Model,
};

use chrono::{Datelike, Duration, Months, NaiveDate};

pub(crate) type CfRanges = Vec<(i32, i32, i32, i32)>;

/// A rule ready to answer for a cell
#[derive(Clone, Debug)]
pub(crate) struct CfPrepared {
    /// The rule as it was prepared: when it differs from the worksheet's, it is prepared again
    pub(crate) source: ConditionalFormatting,
    pub(crate) ranges: CfRanges,
    pub(crate) stop_if_true: bool,
    /// The rule reads cells beyond its range or the date: any change prepares it again
    pub(crate) volatile: bool,
    pub(crate) kind: CfKind,
}

#[derive(Clone, Debug)]
pub(crate) enum CfKind {
    /// Nothing to show: no numbers in the range, a threshold that is not a number...
    Never,
    ColorScale {
        stops: Vec<f64>,
        colors: Vec<String>,
    },
    DataBar {
        min_val: f64,
        span: f64,
        axis_position: f64,
        positive_color: Color,
        negative_color: Color,
        is_gradient: bool,
        show_value: bool,
    },
    IconSet {
        stops: Vec<(f64, bool)>,
        thresholds: Vec<IconThreshold>,
        show_value: bool,
    },
    Rating {
        resolved: Vec<(f64, bool)>,
        icon: Icon,
        color: Color,
        max: u32,
        show_value: bool,
    },
    CellIs {
        operator: ValueOperator,
        threshold: f64,
        threshold2: Option<f64>,
        dxf_id: u32,
    },
    Average {
        avg: f64,
        above: bool,
        dxf_id: u32,
    },
    TopN {
        threshold: f64,
        bottom: bool,
        dxf_id: u32,
    },
    Text {
        operator: TextOperator,
        search: String,
        dxf_id: u32,
    },
    /// The cells where the formula is true
    Formula {
        matches: HashSet<(i32, i32)>,
        dxf_id: u32,
    },
    Unique {
        counts: HashMap<String, u32>,
        dxf_id: u32,
    },
    Duplicate {
        counts: HashMap<String, u32>,
        dxf_id: u32,
    },
    Period {
        from: f64,
        to: f64,
        negate: bool,
        dxf_id: u32,
    },
    Blanks {
        invert: bool,
        dxf_id: u32,
    },
    Errors {
        invert: bool,
        dxf_id: u32,
    },
}

fn contains(range: &(i32, i32, i32, i32), row: i32, column: i32) -> bool {
    let (r1, c1, r2, c2) = *range;
    row >= r1 && row <= r2 && column >= c1 && column <= c2
}

fn touches(ranges: &CfRanges, area: &Area) -> bool {
    let (ar1, ac1) = (area.row, area.column);
    let (ar2, ac2) = (area.row + area.height - 1, area.column + area.width - 1);
    ranges
        .iter()
        .any(|&(r1, c1, r2, c2)| r1 <= ar2 && ar1 <= r2 && c1 <= ac2 && ac1 <= c2)
}

fn has_formula(cfvo: &Cfvo) -> bool {
    matches!(cfvo, Cfvo::Formula(_))
}

impl<'a> Model<'a> {
    /// Evaluates the conditional formatting rules of the workbook: prepares each rule again.
    ///
    /// The result for a cell is computed when it is asked for, by
    /// [Model::get_extended_style_for_cell].
    pub fn evaluate_conditional_formatting(&mut self) {
        self.refresh_conditional_formatting(None);
    }

    /// Prepares the rules again that a change of the cells in `touched` can alter, and those
    /// that are new or different. `None` means anything may have changed.
    pub(crate) fn refresh_conditional_formatting(&mut self, touched: Option<&[Area]>) {
        let sheet_count = self.workbook.worksheets.len();
        let mut state = std::mem::take(&mut self.cf_state);
        state.truncate(sheet_count);
        state.resize_with(sheet_count, Default::default);
        for (sheet, prepared) in state.iter_mut().enumerate() {
            let sheet = sheet as u32;
            let rules = self.workbook.worksheets[sheet as usize]
                .conditional_formatting
                .clone();
            prepared.rules.truncate(rules.len());
            for (i, cf) in rules.iter().enumerate() {
                let keep = match (touched, prepared.rules.get(i)) {
                    (Some(areas), Some(p)) => {
                        p.source == *cf
                            && !p.volatile
                            && !areas
                                .iter()
                                .any(|a| a.sheet == sheet && touches(&p.ranges, a))
                    }
                    _ => false,
                };
                if keep {
                    continue;
                }
                let p = self.prepare_cf_rule(sheet, cf);
                if i < prepared.rules.len() {
                    prepared.rules[i] = p;
                } else {
                    prepared.rules.push(p);
                }
            }
            // Lower priority number = higher priority; the stable sort keeps the order of
            // the worksheet among rules of the same priority.
            let mut order: Vec<usize> = (0..rules.len()).collect();
            order.sort_by_key(|&i| rules[i].priority);
            prepared.order = order;
            prepared.bounds = prepared.rules.iter().fold(None, |acc, p| {
                p.ranges
                    .iter()
                    .fold(acc, |acc, &(r1, c1, r2, c2)| match acc {
                        None => Some((r1, c1, r2, c2)),
                        Some((a, b, c, d)) => Some((a.min(r1), b.min(c1), c.max(r2), d.max(c2))),
                    })
            });
        }
        self.cf_state = state;
    }

    /// Calls `f` with every cell that exists in the ranges
    fn for_each_cf_cell(&self, sheet: u32, ranges: &CfRanges, mut f: impl FnMut(i32, i32, &Cell)) {
        let Ok(ws) = self.workbook.worksheet(sheet) else {
            return;
        };
        let data = &ws.sheet_data;
        let mut rows: Option<Vec<i32>> = None;
        for &(r1, c1, r2, c2) in ranges {
            if r2 - r1 < 256 {
                for row in r1..=r2 {
                    for (column, cell) in data.cells_in_row_between(row, c1, c2) {
                        f(row, column, &cell);
                    }
                }
            } else {
                let rows = rows.get_or_insert_with(|| data.rows());
                let from = rows.partition_point(|&r| r < r1);
                for &row in &rows[from..] {
                    if row > r2 {
                        break;
                    }
                    for (column, cell) in data.cells_in_row_between(row, c1, c2) {
                        f(row, column, &cell);
                    }
                }
            }
        }
    }

    fn cf_value(&self, cell: &Cell) -> CellValue {
        cell.value(&self.workbook.shared_strings, self.language)
    }

    /// The numbers in the ranges
    fn cf_numbers(&self, sheet: u32, ranges: &CfRanges) -> Vec<f64> {
        let mut values = Vec::new();
        self.for_each_cf_cell(sheet, ranges, |_, _, cell| {
            if let CellValue::Number(n) = self.cf_value(cell) {
                values.push(n);
            }
        });
        values
    }

    /// How many times each value appears in the ranges
    fn cf_counts(&self, sheet: u32, ranges: &CfRanges) -> HashMap<String, u32> {
        let mut counts: HashMap<String, u32> = HashMap::new();
        self.for_each_cf_cell(sheet, ranges, |_, _, cell| {
            if let Some(k) = cell_value_key(&self.cf_value(cell)) {
                *counts.entry(k).or_insert(0) += 1;
            }
        });
        counts
    }

    fn prepare_cf_rule(&mut self, sheet: u32, cf: &ConditionalFormatting) -> CfPrepared {
        let ranges = parse_sqref(&cf.range);
        let mut p = CfPrepared {
            source: cf.clone(),
            ranges,
            stop_if_true: false,
            volatile: false,
            kind: CfKind::Never,
        };
        if p.ranges.is_empty() {
            return p;
        }
        let ranges = p.ranges.clone();
        let (kind, stop_if_true, volatile) = self.prepare_cf_kind(sheet, &cf.cf_rule, &ranges);
        p.kind = kind;
        p.stop_if_true = stop_if_true;
        p.volatile = volatile;
        p
    }

    /// Returns the kind, `stop_if_true` and whether the rule is volatile
    fn prepare_cf_kind(
        &mut self,
        sheet: u32,
        rule: &CfRule,
        ranges: &CfRanges,
    ) -> (CfKind, bool, bool) {
        match rule {
            CfRule::ColorScale { thresholds } => {
                let volatile = thresholds.iter().any(|t| has_formula(&t.cfvo));
                if thresholds.len() < 2 {
                    return (CfKind::Never, false, volatile);
                }
                let values = self.cf_numbers(sheet, ranges);
                if values.is_empty() {
                    return (CfKind::Never, false, volatile);
                }
                let colors: Vec<String> = thresholds
                    .iter()
                    .map(|t| t.color.to_rgb(&self.workbook.theme))
                    .collect();
                let mut stops: Vec<f64> = Vec::with_capacity(thresholds.len());
                for t in thresholds {
                    stops.push(self.resolve_cfvo(&t.cfvo, &values, sheet));
                }
                // Excel sorts only the threshold values, keeping colors at their original
                // positional indices. A formula cfvo that resolves out-of-order must be sorted
                // into place while color[i] still maps to the i-th stop in sorted order.
                stops.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                (CfKind::ColorScale { stops, colors }, false, volatile)
            }
            CfRule::DataBar {
                min,
                max,
                positive_color,
                negative_color,
                is_gradient,
                show_value,
            } => {
                let volatile =
                    min.as_ref().is_some_and(has_formula) || max.as_ref().is_some_and(has_formula);
                let values = self.cf_numbers(sheet, ranges);
                if values.is_empty() {
                    return (CfKind::Never, false, volatile);
                }
                let min_val = match min {
                    Some(cfvo) => self.resolve_cfvo(cfvo, &values, sheet),
                    None => values.iter().cloned().fold(0.0_f64, f64::min),
                };
                let max_val = match max {
                    Some(cfvo) => self.resolve_cfvo(cfvo, &values, sheet),
                    None => values.iter().cloned().fold(0.0_f64, f64::max),
                };
                let span = max_val - min_val;
                if span.abs() < f64::EPSILON {
                    return (CfKind::Never, false, volatile);
                }
                let axis_position = (-min_val / span).clamp(0.0, 1.0);
                (
                    CfKind::DataBar {
                        min_val,
                        span,
                        axis_position,
                        positive_color: positive_color.clone(),
                        negative_color: negative_color.clone(),
                        is_gradient: *is_gradient,
                        show_value: *show_value,
                    },
                    false,
                    volatile,
                )
            }
            CfRule::IconSet {
                thresholds,
                show_value,
            } => {
                let volatile = thresholds.iter().any(|t| has_formula(&t.cfvo));
                if thresholds.is_empty() {
                    return (CfKind::Never, false, volatile);
                }
                let values = self.cf_numbers(sheet, ranges);
                let stops: Vec<(f64, bool)> = thresholds
                    .iter()
                    .map(|t| (self.resolve_cfvo(&t.cfvo, &values, sheet), t.is_strict))
                    .collect();
                (
                    CfKind::IconSet {
                        stops,
                        thresholds: thresholds.clone(),
                        show_value: *show_value,
                    },
                    false,
                    volatile,
                )
            }
            CfRule::IconRating {
                icon,
                color,
                show_value,
                thresholds,
            } => {
                let volatile = thresholds.iter().any(|(c, _)| has_formula(c));
                if thresholds.is_empty() {
                    return (CfKind::Never, false, volatile);
                }
                let values = self.cf_numbers(sheet, ranges);
                let resolved: Vec<(f64, bool)> = thresholds
                    .iter()
                    .map(|(cfvo, is_strict)| (self.resolve_cfvo(cfvo, &values, sheet), *is_strict))
                    .collect();
                (
                    CfKind::Rating {
                        resolved,
                        icon: icon.clone(),
                        color: color.clone(),
                        max: thresholds.len() as u32,
                        show_value: *show_value,
                    },
                    false,
                    volatile,
                )
            }
            CfRule::CellIs {
                operator,
                formula,
                formula2,
                dxf_id,
                stop_if_true,
            } => {
                // The thresholds are formulas: they can read any cell
                let Some(threshold) = self.evaluate_formula(formula, sheet) else {
                    return (CfKind::Never, *stop_if_true, true);
                };
                let threshold2 = formula2
                    .as_deref()
                    .and_then(|f| self.evaluate_formula(f, sheet));
                (
                    CfKind::CellIs {
                        operator: operator.clone(),
                        threshold,
                        threshold2,
                        dxf_id: *dxf_id,
                    },
                    *stop_if_true,
                    true,
                )
            }
            CfRule::Formula {
                formula,
                dxf_id,
                stop_if_true,
            } => {
                let matches = self.cf_formula_matches(sheet, formula, ranges);
                (
                    CfKind::Formula {
                        matches,
                        dxf_id: *dxf_id,
                    },
                    *stop_if_true,
                    true,
                )
            }
            CfRule::DuplicateValues {
                dxf_id,
                stop_if_true,
            } => (
                CfKind::Duplicate {
                    counts: self.cf_counts(sheet, ranges),
                    dxf_id: *dxf_id,
                },
                *stop_if_true,
                false,
            ),
            CfRule::UniqueValues {
                dxf_id,
                stop_if_true,
            } => (
                CfKind::Unique {
                    counts: self.cf_counts(sheet, ranges),
                    dxf_id: *dxf_id,
                },
                *stop_if_true,
                false,
            ),
            CfRule::AboveAverage {
                dxf_id,
                stop_if_true,
            }
            | CfRule::BelowAverage {
                dxf_id,
                stop_if_true,
            } => {
                let above = matches!(rule, CfRule::AboveAverage { .. });
                let values = self.cf_numbers(sheet, ranges);
                if values.is_empty() {
                    return (CfKind::Never, *stop_if_true, false);
                }
                let avg = values.iter().sum::<f64>() / values.len() as f64;
                (
                    CfKind::Average {
                        avg,
                        above,
                        dxf_id: *dxf_id,
                    },
                    *stop_if_true,
                    false,
                )
            }
            CfRule::Top10 {
                rank,
                percent,
                dxf_id,
                stop_if_true,
            }
            | CfRule::Bottom10 {
                rank,
                percent,
                dxf_id,
                stop_if_true,
            } => {
                let bottom = matches!(rule, CfRule::Bottom10 { .. });
                let values = self.cf_numbers(sheet, ranges);
                if values.is_empty() {
                    return (CfKind::Never, *stop_if_true, false);
                }
                let n = if *percent {
                    ((*rank as f64 / 100.0) * values.len() as f64).ceil() as usize
                } else {
                    *rank as usize
                }
                .max(1);
                let mut sorted = values;
                if bottom {
                    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                } else {
                    sorted.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
                }
                let threshold = sorted[n.min(sorted.len()) - 1];
                (
                    CfKind::TopN {
                        threshold,
                        bottom,
                        dxf_id: *dxf_id,
                    },
                    *stop_if_true,
                    false,
                )
            }
            CfRule::Text {
                operator,
                value,
                dxf_id,
                stop_if_true,
            } => (
                CfKind::Text {
                    operator: operator.clone(),
                    search: value.to_lowercase(),
                    dxf_id: *dxf_id,
                },
                *stop_if_true,
                false,
            ),
            CfRule::TimePeriod {
                time_period,
                date1,
                date2,
                dxf_id,
                stop_if_true,
            } => {
                // The result depends on today
                match self.cf_period(time_period, date1.as_deref(), date2.as_deref()) {
                    Some((from, to)) => (
                        CfKind::Period {
                            from,
                            to,
                            negate: matches!(time_period, PeriodType::NotBetween),
                            dxf_id: *dxf_id,
                        },
                        *stop_if_true,
                        true,
                    ),
                    None => (CfKind::Never, *stop_if_true, true),
                }
            }
            CfRule::Blanks {
                dxf_id,
                stop_if_true,
            } => (
                CfKind::Blanks {
                    invert: false,
                    dxf_id: *dxf_id,
                },
                *stop_if_true,
                false,
            ),
            CfRule::NotBlanks {
                dxf_id,
                stop_if_true,
            } => (
                CfKind::Blanks {
                    invert: true,
                    dxf_id: *dxf_id,
                },
                *stop_if_true,
                false,
            ),
            CfRule::Errors {
                dxf_id,
                stop_if_true,
            } => (
                CfKind::Errors {
                    invert: false,
                    dxf_id: *dxf_id,
                },
                *stop_if_true,
                false,
            ),
            CfRule::NoErrors {
                dxf_id,
                stop_if_true,
            } => (
                CfKind::Errors {
                    invert: true,
                    dxf_id: *dxf_id,
                },
                *stop_if_true,
                false,
            ),
            // The fork does not know what it says
            CfRule::Unsupported { .. } => (CfKind::Never, false, false),
        }
    }

    /// The cells of the ranges where the formula of a rule is true.
    ///
    /// The formula is parsed once using the top-left cell of the bounding box of all the areas
    /// as the anchor.
    fn cf_formula_matches(
        &mut self,
        sheet: u32,
        formula: &str,
        ranges: &CfRanges,
    ) -> HashSet<(i32, i32)> {
        let mut matches = HashSet::new();
        let Some((anchor_row, anchor_col)) = ranges
            .iter()
            .map(|&(r1, c1, _, _)| (r1, c1))
            .reduce(|(r, c), (r1, c1)| (r.min(r1), c.min(c1)))
        else {
            return matches;
        };
        let body = formula.trim().strip_prefix('=').unwrap_or(formula.trim());
        if body.is_empty() {
            return matches;
        }
        let sheet_name = match self.workbook.worksheets.get(sheet as usize) {
            Some(ws) => ws.get_name(),
            None => return matches,
        };
        let context_rc = CellReferenceRC {
            sheet: sheet_name,
            row: anchor_row,
            column: anchor_col,
        };
        // CF formulas are stored internally in English.
        let node = self.parse_internal_formula(body, &context_rc);
        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for column in c1..=c2 {
                    let ctx = CellReferenceIndex { sheet, row, column };
                    let hit = match self.evaluate_node_in_context(&node, ctx) {
                        CalcResult::Number(n) => n != 0.0,
                        CalcResult::Boolean(b) => b,
                        _ => false,
                    };
                    if hit {
                        matches.insert((row, column));
                    }
                }
            }
        }
        matches
    }

    /// The first and last day of a time period rule, as serial numbers
    fn cf_period(
        &self,
        period: &PeriodType,
        date1: Option<&str>,
        date2: Option<&str>,
    ) -> Option<(f64, f64)> {
        let today_serial = crate::tz::excel_serial_for_now(&self.tz)?.floor() as i64;
        let today = from_excel_date(today_serial).ok()?;
        let serial_of = |d: NaiveDate| -> f64 {
            date_to_serial_number(d.day(), d.month(), d.year()).unwrap_or(0) as f64
        };
        let t = today_serial as f64;
        let monday = || today - Duration::days(today.weekday().num_days_from_monday() as i64);
        Some(match period {
            PeriodType::Yesterday => (t - 1.0, t - 1.0),
            PeriodType::Today => (t, t),
            PeriodType::Tomorrow => (t + 1.0, t + 1.0),
            PeriodType::Last7Days => (t - 6.0, t),
            PeriodType::Next7Days => (t, t + 6.0),
            PeriodType::LastWeek => {
                let this_mon = monday();
                (
                    serial_of(this_mon - Duration::days(7)),
                    serial_of(this_mon - Duration::days(1)),
                )
            }
            PeriodType::ThisWeek => {
                let this_mon = monday();
                (serial_of(this_mon), serial_of(this_mon + Duration::days(6)))
            }
            PeriodType::NextWeek => {
                let next_mon = monday() + Duration::days(7);
                (serial_of(next_mon), serial_of(next_mon + Duration::days(6)))
            }
            PeriodType::LastMonth => {
                let this_month_start = NaiveDate::from_ymd_opt(today.year(), today.month(), 1)?;
                let last_month_end = this_month_start - Duration::days(1);
                let last_month_start =
                    NaiveDate::from_ymd_opt(last_month_end.year(), last_month_end.month(), 1)?;
                (serial_of(last_month_start), serial_of(last_month_end))
            }
            PeriodType::ThisMonth => {
                let start = NaiveDate::from_ymd_opt(today.year(), today.month(), 1)?;
                let end = start + Months::new(1) - Duration::days(1);
                (serial_of(start), serial_of(end))
            }
            PeriodType::NextMonth => {
                let this_start = NaiveDate::from_ymd_opt(today.year(), today.month(), 1)?;
                let next_start = this_start + Months::new(1);
                let next_end = next_start + Months::new(1) - Duration::days(1);
                (serial_of(next_start), serial_of(next_end))
            }
            PeriodType::LastYear | PeriodType::ThisYear | PeriodType::NextYear => {
                let y = today.year()
                    + match period {
                        PeriodType::LastYear => -1,
                        PeriodType::NextYear => 1,
                        _ => 0,
                    };
                let start = NaiveDate::from_ymd_opt(y, 1, 1)?;
                let end = NaiveDate::from_ymd_opt(y, 12, 31)?;
                (serial_of(start), serial_of(end))
            }
            PeriodType::Between | PeriodType::NotBetween => {
                let s1 = parse_cf_date_bound(date1?)?;
                let s2 = parse_cf_date_bound(date2?)?;
                (s1.min(s2), s1.max(s2))
            }
        })
    }

    /// The results of the rules for a cell, in the order of evaluation: the rules of higher
    /// priority first. A rule that stops if true leaves only its own result.
    pub(crate) fn cf_results_for_cell(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Vec<CfCellResult> {
        let mut results: Vec<CfCellResult> = Vec::new();
        let Some(state) = self.cf_state.get(sheet as usize) else {
            return results;
        };
        match state.bounds {
            Some((r1, c1, r2, c2)) if contains(&(r1, c1, r2, c2), row, column) => {}
            _ => return results,
        }
        let mut value: Option<CellValue> = None;
        for &i in &state.order {
            let Some(p) = state.rules.get(i) else {
                continue;
            };
            for range in &p.ranges {
                if !contains(range, row, column) {
                    continue;
                }
                let value = value.get_or_insert_with(|| {
                    self.get_cell_value_by_index(sheet, row, column)
                        .unwrap_or(CellValue::None)
                });
                if let Some(result) = self.cf_result(p, sheet, row, column, value) {
                    if p.stop_if_true {
                        results = vec![result];
                    } else {
                        results.push(result);
                    }
                }
            }
        }
        results
    }

    fn cf_result(
        &self,
        p: &CfPrepared,
        sheet: u32,
        row: i32,
        column: i32,
        value: &CellValue,
    ) -> Option<CfCellResult> {
        let number = match value {
            CellValue::Number(n) => Some(*n),
            _ => None,
        };
        match &p.kind {
            CfKind::Never => None,
            CfKind::ColorScale { stops, colors } => {
                let v = number?;
                Some(CfCellResult::ColorScale(Color::Rgb(interpolate_color(
                    v, stops, colors,
                ))))
            }
            CfKind::DataBar {
                min_val,
                span,
                axis_position,
                positive_color,
                negative_color,
                is_gradient,
                show_value,
            } => {
                let v = number?;
                Some(CfCellResult::DataBar {
                    positive_color: positive_color.clone(),
                    negative_color: negative_color.clone(),
                    is_gradient: *is_gradient,
                    value: ((v - min_val) / span).clamp(0.0, 1.0),
                    axis_position: *axis_position,
                    show_value: *show_value,
                })
            }
            CfKind::IconSet {
                stops,
                thresholds,
                show_value,
            } => {
                let v = number?;
                let idx = (compute_icon_index(v, stops) as usize).min(thresholds.len() - 1);
                Some(CfCellResult::Icon {
                    icon: thresholds[idx].icon.clone(),
                    color: thresholds[idx].color.clone(),
                    show_value: *show_value,
                })
            }
            CfKind::Rating {
                resolved,
                icon,
                color,
                max,
                show_value,
            } => {
                let v = number?;
                // Thresholds are stored lowest-value-first. count = how many thresholds the
                // cell value exceeds; is_strict=true means v >= value, false means v > value.
                let mut count = 0u32;
                for &(threshold_val, is_strict) in resolved.iter().rev() {
                    let exceeds = if is_strict {
                        v >= threshold_val
                    } else {
                        v > threshold_val
                    };
                    if exceeds {
                        count += 1;
                    }
                }
                Some(CfCellResult::Rating {
                    icon: icon.clone(),
                    count: count.min(*max),
                    max: *max,
                    color: color.clone(),
                    show_value: *show_value,
                })
            }
            CfKind::CellIs {
                operator,
                threshold,
                threshold2,
                dxf_id,
            } => {
                let v = number?;
                let threshold = *threshold;
                let matches = match operator {
                    ValueOperator::Equal => (v - threshold).abs() < f64::EPSILON,
                    ValueOperator::GreaterThan => v > threshold,
                    ValueOperator::GreaterThanOrEqual => v >= threshold,
                    ValueOperator::LessThan => v < threshold,
                    ValueOperator::LessThanOrEqual => v <= threshold,
                    ValueOperator::NotEqual => (v - threshold).abs() >= f64::EPSILON,
                    ValueOperator::Between => {
                        let t2 = threshold2.unwrap_or(threshold);
                        v >= threshold.min(t2) && v <= threshold.max(t2)
                    }
                    ValueOperator::NotBetween => {
                        let t2 = threshold2.unwrap_or(threshold);
                        v < threshold.min(t2) || v > threshold.max(t2)
                    }
                };
                matches.then_some(CfCellResult::Dxf(*dxf_id))
            }
            CfKind::Average { avg, above, dxf_id } => {
                let v = number?;
                ((*above && v > *avg) || (!*above && v < *avg))
                    .then_some(CfCellResult::Dxf(*dxf_id))
            }
            CfKind::TopN {
                threshold,
                bottom,
                dxf_id,
            } => {
                let v = number?;
                let matches = if *bottom {
                    v <= *threshold
                } else {
                    v >= *threshold
                };
                matches.then_some(CfCellResult::Dxf(*dxf_id))
            }
            CfKind::Text {
                operator,
                search,
                dxf_id,
            } => {
                let CellValue::String(s) = value else {
                    return None;
                };
                let cell_lower = s.to_lowercase();
                let matches = match operator {
                    TextOperator::Contains => cell_lower.contains(search.as_str()),
                    TextOperator::DoesNotContain => !cell_lower.contains(search.as_str()),
                    TextOperator::BeginsWith => cell_lower.starts_with(search.as_str()),
                    TextOperator::EndsWith => cell_lower.ends_with(search.as_str()),
                    TextOperator::Equals => cell_lower == search.as_str(),
                };
                matches.then_some(CfCellResult::Dxf(*dxf_id))
            }
            CfKind::Formula { matches, dxf_id } => matches
                .contains(&(row, column))
                .then_some(CfCellResult::Dxf(*dxf_id)),
            CfKind::Unique { counts, dxf_id } => {
                let k = cell_value_key(value)?;
                (counts.get(&k).copied().unwrap_or(0) == 1).then_some(CfCellResult::Dxf(*dxf_id))
            }
            CfKind::Duplicate { counts, dxf_id } => {
                let k = cell_value_key(value)?;
                (counts.get(&k).copied().unwrap_or(0) > 1).then_some(CfCellResult::Dxf(*dxf_id))
            }
            CfKind::Period {
                from,
                to,
                negate,
                dxf_id,
            } => {
                let v = number?;
                let day = v.floor();
                let inside = day >= *from && day <= *to;
                (inside != *negate).then_some(CfCellResult::Dxf(*dxf_id))
            }
            CfKind::Blanks { invert, dxf_id } => {
                let is_blank = matches!(value, CellValue::None);
                (is_blank != *invert).then_some(CfCellResult::Dxf(*dxf_id))
            }
            CfKind::Errors { invert, dxf_id } => {
                let is_error = self
                    .workbook
                    .worksheet(sheet)
                    .ok()
                    .and_then(|ws| ws.cell(row, column))
                    .is_some_and(|c| c.get_type() == CellType::ErrorValue);
                (is_error != *invert).then_some(CfCellResult::Dxf(*dxf_id))
            }
        }
    }
}

/// The prepared rules of one sheet
#[derive(Clone, Debug, Default)]
pub(crate) struct CfSheetState {
    /// In the order of the worksheet's rules
    pub(crate) rules: Vec<CfPrepared>,
    /// The indices of `rules` by priority
    pub(crate) order: Vec<usize>,
    /// The smallest area that holds every range of every rule
    pub(crate) bounds: Option<(i32, i32, i32, i32)>,
}
