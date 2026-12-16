use crate::expressions::utils::parse_reference_a1;
use crate::number_format::parse_finite_number;
use crate::{
    cf_types::{
        CfCellResult, CfDataBar, CfIcon, CfRating, CfRule, CfRuleInput, Cfvo,
        ConditionalFormatting, ConditionalFormattingView, ExtendedStyle,
    },
    expressions::types::CellReferenceRC,
    types::Dxf,
    Model,
};

// ---------------------------------------------------------------------------
// Free helper functions for CF evaluation
// ---------------------------------------------------------------------------

/// Parses a space-separated sqref like "A1:C3 E5" into a list of (row1,col1,row2,col2) tuples.
pub(crate) fn parse_sqref(sqref: &str) -> Vec<(i32, i32, i32, i32)> {
    sqref
        .split_whitespace()
        .filter_map(parse_range_part)
        .collect()
}

fn parse_range_part(s: &str) -> Option<(i32, i32, i32, i32)> {
    let upper = s.to_uppercase();
    let parts: Vec<&str> = upper.splitn(2, ':').collect();
    match parts.len() {
        1 => {
            let r = parse_reference_a1(parts[0])?;
            Some((r.row, r.column, r.row, r.column))
        }
        2 => {
            let r1 = parse_reference_a1(parts[0])?;
            let r2 = parse_reference_a1(parts[1])?;
            let (row_min, row_max) = (r1.row.min(r2.row), r1.row.max(r2.row));
            let (col_min, col_max) = (r1.column.min(r2.column), r1.column.max(r2.column));
            Some((row_min, col_min, row_max, col_max))
        }
        _ => None,
    }
}

/// Interpolates a color along the color scale for a given value.
pub(crate) fn interpolate_color(v: f64, thresholds: &[f64], colors: &[String]) -> String {
    let n = thresholds.len();
    if n == 0 || colors.len() != n {
        return "#000000".to_string();
    }
    if v <= thresholds[0] {
        return colors[0].clone();
    }
    if v >= thresholds[n - 1] {
        return colors[n - 1].clone();
    }
    for i in 0..n - 1 {
        if v >= thresholds[i] && v <= thresholds[i + 1] {
            let span = thresholds[i + 1] - thresholds[i];
            let t = if span.abs() < f64::EPSILON {
                0.0
            } else {
                (v - thresholds[i]) / span
            };
            return lerp_color(&colors[i], &colors[i + 1], t);
        }
    }
    colors[0].clone()
}

fn lerp_color(c1: &str, c2: &str, t: f64) -> String {
    let (r1, g1, b1) = parse_hex_color(c1);
    let (r2, g2, b2) = parse_hex_color(c2);
    let r = (r1 as f64 + (r2 as f64 - r1 as f64) * t).round() as u8;
    let g = (g1 as f64 + (g2 as f64 - g1 as f64) * t).round() as u8;
    let b = (b1 as f64 + (b2 as f64 - b1 as f64) * t).round() as u8;
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn parse_hex_color(s: &str) -> (u8, u8, u8) {
    let s = s.trim_start_matches('#');
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(0);
        let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(0);
        let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(0);
        (r, g, b)
    } else {
        (0, 0, 0)
    }
}

/// Returns the 0-indexed icon position for `v` given the ordered thresholds.
/// The icon with index `i` applies when `v >= thresholds[i]`.
pub(crate) fn compute_icon_index(v: f64, thresholds: &[(f64, bool)]) -> u32 {
    let mut idx = 0u32;
    for (i, &(value, is_strict)) in thresholds.iter().enumerate() {
        if v > value || (v == value && is_strict) {
            idx = i as u32;
        }
    }
    idx
}

/// Parses a date bound of a Between/NotBetween time-period rule: either a
/// date string in any format DATEVALUE accepts (e.g. "2025-04-25",
/// "4/25/2025") or a plain Excel serial number.
pub(crate) fn parse_cf_date_bound(value: &str) -> Option<f64> {
    let trimmed = value.trim();
    if let Ok(serial) = crate::functions::date_and_time::parse_datevalue_text(trimmed) {
        return Some(serial as f64);
    }
    parse_finite_number(trimmed).map(f64::floor)
}

/// Stable string key for a CellValue, used for duplicate detection.
pub(crate) fn cell_value_key(v: &crate::cell::CellValue) -> Option<String> {
    use crate::cell::CellValue;
    match v {
        CellValue::Number(n) => Some(format!("{n}")),
        CellValue::String(s) => Some(s.to_lowercase()),
        CellValue::Boolean(b) => Some(b.to_string()),
        CellValue::None => None,
    }
}

impl<'a> Model<'a> {
    /// Resolves a Cfvo threshold to a concrete f64 value.
    pub(crate) fn resolve_cfvo(&mut self, cfvo: &Cfvo, values: &[f64], sheet: u32) -> f64 {
        match cfvo {
            Cfvo::Min => values.iter().cloned().fold(f64::INFINITY, f64::min),
            Cfvo::Max => values.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
            Cfvo::Number(n) => *n,
            Cfvo::Percent(p) => {
                if values.is_empty() {
                    return 0.0;
                }
                let min = values.iter().cloned().fold(f64::INFINITY, f64::min);
                let max = values.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                let p = *p;
                min + (max - min) * p / 100.0
            }
            Cfvo::Percentile(p) => {
                if values.is_empty() {
                    return 0.0;
                }
                let mut sorted = values.to_vec();
                sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let idx = ((p / 100.0) * (sorted.len() - 1) as f64).floor() as usize;
                sorted[idx.min(sorted.len() - 1)]
            }
            Cfvo::Formula(f) => self.evaluate_formula(f, sheet).unwrap_or(0.0),
        }
    }

    // -----------------------------------------------------------------------

    /// Returns the extended cell style for (`sheet`, `row`, `column`), including
    /// any conditional-formatting overlay computed by the last evaluate() call.
    pub fn get_extended_style_for_cell(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<ExtendedStyle, String> {
        let base = self.get_style_for_cell(sheet, row, column)?;
        let extended = self.cf_results_for_cell(sheet, row, column);
        if extended.is_empty() {
            return Ok(ExtendedStyle {
                style: base,
                icon: None,
                data_bar: None,
                rating: None,
            });
        }
        let mut style = base;
        let mut icon = None;
        let mut data_bar = None;
        let mut rating = None;
        // `extended` contains the cached conditional-formatting results for this cell in the
        // order produced by the evaluator. Dxf results accumulate as we iterate; for exclusive
        // types (ColorScale, DataBar, Icon, Rating), the last assignment in this evaluated
        // result order wins.
        for cf_result in &extended {
            match cf_result {
                CfCellResult::Dxf(dxf_id) => {
                    if let Some(dxf) = self.workbook.styles.dxfs.get(*dxf_id as usize) {
                        style = dxf.apply_to(&style);
                    }
                }
                CfCellResult::ColorScale(color) => {
                    style.fill.color = color.clone();
                }
                CfCellResult::DataBar {
                    positive_color,
                    negative_color,
                    is_gradient,
                    value,
                    axis_position,
                    show_value,
                } => {
                    data_bar = Some(CfDataBar {
                        positive_color: positive_color.clone(),
                        negative_color: negative_color.clone(),
                        is_gradient: *is_gradient,
                        value: *value,
                        axis_position: *axis_position,
                        show_value: *show_value,
                    });
                }
                CfCellResult::Icon {
                    icon: cf_icon,
                    color,
                    show_value,
                } => {
                    icon = Some(CfIcon {
                        icon: cf_icon.clone(),
                        color: color.clone(),
                        show_value: *show_value,
                    });
                }
                CfCellResult::Rating {
                    icon: cf_icon,
                    count,
                    max,
                    color,
                    show_value,
                } => {
                    rating = Some(CfRating {
                        icon: cf_icon.clone(),
                        count: *count,
                        max: *max,
                        color: color.clone(),
                        show_value: *show_value,
                    });
                }
            }
        }
        Ok(ExtendedStyle {
            style,
            icon,
            data_bar,
            rating,
        })
    }

    // -----------------------------------------------------------------------
    // CRUD API for conditional formatting rules
    // -----------------------------------------------------------------------

    /// Appends `dxf` to the workbook's dxf table and returns its new index.
    fn create_dxf(&mut self, dxf: Dxf) -> u32 {
        let id = self.workbook.styles.dxfs.len() as u32;
        self.workbook.styles.dxfs.push(dxf);
        id
    }

    /// Converts a `CfRuleInput` into a stored `CfRule`, creating a dxf entry when a format is provided.
    fn cf_rule_from_input(&mut self, rule: CfRuleInput) -> CfRule {
        match rule {
            CfRuleInput::ColorScale { thresholds } => CfRule::ColorScale { thresholds },
            CfRuleInput::CellIs {
                operator,
                formula,
                formula2,
                format,
                stop_if_true,
            } => CfRule::CellIs {
                operator,
                formula,
                formula2,
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::Text {
                operator,
                value,
                format,
                stop_if_true,
            } => CfRule::Text {
                operator,
                value,
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::Formula {
                formula,
                format,
                stop_if_true,
            } => CfRule::Formula {
                formula,
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::TimePeriod {
                time_period,
                date1,
                date2,
                format,
                stop_if_true,
            } => CfRule::TimePeriod {
                time_period,
                date1,
                date2,
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::DuplicateValues {
                format,
                stop_if_true,
            } => CfRule::DuplicateValues {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::UniqueValues {
                format,
                stop_if_true,
            } => CfRule::UniqueValues {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::Blanks {
                format,
                stop_if_true,
            } => CfRule::Blanks {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::NotBlanks {
                format,
                stop_if_true,
            } => CfRule::NotBlanks {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::Errors {
                format,
                stop_if_true,
            } => CfRule::Errors {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::NoErrors {
                format,
                stop_if_true,
            } => CfRule::NoErrors {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::AboveAverage {
                format,
                stop_if_true,
            } => CfRule::AboveAverage {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::BelowAverage {
                format,
                stop_if_true,
            } => CfRule::BelowAverage {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::Top10 {
                rank,
                percent,
                format,
                stop_if_true,
            } => CfRule::Top10 {
                rank,
                percent,
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::Bottom10 {
                rank,
                percent,
                format,
                stop_if_true,
            } => CfRule::Bottom10 {
                rank,
                percent,
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::DataBar {
                min,
                max,
                positive_color,
                negative_color,
                is_gradient,
                show_value,
            } => CfRule::DataBar {
                min,
                max,
                positive_color,
                negative_color,
                is_gradient,
                show_value,
            },
            CfRuleInput::IconSet {
                thresholds,
                show_value,
            } => CfRule::IconSet {
                thresholds,
                show_value,
            },
            CfRuleInput::IconRating {
                icon,
                color,
                thresholds,
                show_value,
            } => CfRule::IconRating {
                icon,
                color,
                thresholds,
                show_value,
            },
        }
    }

    /// The anchor used to parse/stringify a conditional-formatting formula on
    /// `sheet`. References round trip identically regardless of the anchor, so a
    /// fixed A1 anchor is enough.
    fn cf_formula_context(&self, sheet: u32) -> CellReferenceRC {
        let sheet_name = self
            .workbook
            .worksheets
            .get(sheet as usize)
            .map(|w| w.get_name())
            .unwrap_or_default();
        CellReferenceRC {
            sheet: sheet_name,
            row: 1,
            column: 1,
        }
    }

    /// Translates every formula in a CF rule input from the active
    /// language/locale into the internal English representation that is stored.
    ///
    /// This runs before the rule is materialized (and before any dxf entry is
    /// created), so an invalid formula fails the whole operation without leaving
    /// behind an orphan dxf or storing a non-canonical formula that would later
    /// fail to parse as English.
    fn cf_rule_input_to_internal(
        &mut self,
        rule: &mut CfRuleInput,
        sheet: u32,
    ) -> Result<(), String> {
        let ctx = self.cf_formula_context(sheet);
        match rule {
            CfRuleInput::CellIs {
                formula, formula2, ..
            } => {
                *formula = self.user_formula_to_internal(formula, &ctx)?;
                if let Some(f2) = formula2 {
                    *f2 = self.user_formula_to_internal(f2, &ctx)?;
                }
            }
            CfRuleInput::Formula { formula, .. } => {
                *formula = self.user_formula_to_internal(formula, &ctx)?;
            }
            CfRuleInput::ColorScale { thresholds } => {
                for t in thresholds {
                    self.cfvo_to_internal(&mut t.cfvo, &ctx)?;
                }
            }
            CfRuleInput::DataBar { min, max, .. } => {
                if let Some(min) = min {
                    self.cfvo_to_internal(min, &ctx)?;
                }
                if let Some(max) = max {
                    self.cfvo_to_internal(max, &ctx)?;
                }
            }
            CfRuleInput::IconSet { thresholds, .. } => {
                for t in thresholds {
                    self.cfvo_to_internal(&mut t.cfvo, &ctx)?;
                }
            }
            CfRuleInput::IconRating { thresholds, .. } => {
                for (cfvo, _) in thresholds {
                    self.cfvo_to_internal(cfvo, &ctx)?;
                }
            }
            // Remaining rule kinds carry no formula strings.
            _ => {}
        }
        Ok(())
    }

    fn cfvo_to_internal(&mut self, cfvo: &mut Cfvo, ctx: &CellReferenceRC) -> Result<(), String> {
        if let Cfvo::Formula(f) = cfvo {
            *f = self.user_formula_to_internal(f, ctx)?;
        }
        Ok(())
    }

    /// Translates every formula in a CF rule from the internal English
    /// representation into the active language/locale for display.
    fn cf_rule_to_display(&self, rule: &mut CfRule, sheet: u32) {
        let ctx = self.cf_formula_context(sheet);
        match rule {
            CfRule::CellIs {
                formula, formula2, ..
            } => {
                *formula = self.internal_formula_to_display(formula, &ctx);
                if let Some(f2) = formula2 {
                    *f2 = self.internal_formula_to_display(f2, &ctx);
                }
            }
            CfRule::Formula { formula, .. } => {
                *formula = self.internal_formula_to_display(formula, &ctx);
            }
            CfRule::ColorScale { thresholds } => {
                for t in thresholds {
                    self.cfvo_to_display(&mut t.cfvo, &ctx);
                }
            }
            CfRule::DataBar { min, max, .. } => {
                if let Some(min) = min {
                    self.cfvo_to_display(min, &ctx);
                }
                if let Some(max) = max {
                    self.cfvo_to_display(max, &ctx);
                }
            }
            CfRule::IconSet { thresholds, .. } => {
                for t in thresholds {
                    self.cfvo_to_display(&mut t.cfvo, &ctx);
                }
            }
            CfRule::IconRating { thresholds, .. } => {
                for (cfvo, _) in thresholds {
                    self.cfvo_to_display(cfvo, &ctx);
                }
            }
            _ => {}
        }
    }

    fn cfvo_to_display(&self, cfvo: &mut Cfvo, ctx: &CellReferenceRC) {
        if let Cfvo::Formula(f) = cfvo {
            *f = self.internal_formula_to_display(f, ctx);
        }
    }

    /// Returns all CF rules for the given sheet, sorted by priority descending
    /// (highest priority first).
    ///
    /// Each entry carries its `index` into the worksheet's stored
    /// `conditional_formatting` vector so callers can pass it back to the
    /// index-based mutators ([`Self::get_dxf_for_conditional_formatting`],
    /// [`Self::update_conditional_formatting`], [`Self::delete_conditional_formatting`],
    /// [`Self::raise_conditional_formatting_priority`],
    /// [`Self::lower_conditional_formatting_priority`]) without having to infer the
    /// index from the display position.
    ///
    /// Formulas are stored internally in English; they are translated into the
    /// active language/locale for display.
    pub fn get_conditional_formatting_list(
        &self,
        sheet: u32,
    ) -> Result<Vec<ConditionalFormattingView>, String> {
        let mut list: Vec<(usize, ConditionalFormatting)> = self
            .workbook
            .worksheet(sheet)?
            .conditional_formatting
            .iter()
            .cloned()
            .enumerate()
            .collect();
        // sort by priority descending (highest first)
        list.sort_by_key(|(_, cf)| std::cmp::Reverse(cf.priority));
        let mut result = Vec::with_capacity(list.len());
        for (index, mut cf) in list {
            self.cf_rule_to_display(&mut cf.cf_rule, sheet);
            result.push(ConditionalFormattingView {
                index,
                range: cf.range,
                cf_rule: cf.cf_rule,
                priority: cf.priority,
            });
        }
        Ok(result)
    }

    /// Returns the differential format (Dxf) for the CF rule at `index` on `sheet`,
    /// or `None` if the rule type has no dxf (e.g. ColorScale, DataBar, IconSet).
    pub fn get_dxf_for_conditional_formatting(
        &self,
        sheet: u32,
        index: usize,
    ) -> Result<Option<Dxf>, String> {
        let ws = self.workbook.worksheet(sheet)?;
        let cf = ws
            .conditional_formatting
            .get(index)
            .ok_or_else(|| format!("Conditional formatting index {index} out of bounds"))?;
        let dxf_id = match &cf.cf_rule {
            CfRule::CellIs { dxf_id, .. }
            | CfRule::Text { dxf_id, .. }
            | CfRule::TimePeriod { dxf_id, .. }
            | CfRule::DuplicateValues { dxf_id, .. }
            | CfRule::UniqueValues { dxf_id, .. }
            | CfRule::Blanks { dxf_id, .. }
            | CfRule::NotBlanks { dxf_id, .. }
            | CfRule::Errors { dxf_id, .. }
            | CfRule::NoErrors { dxf_id, .. }
            | CfRule::AboveAverage { dxf_id, .. }
            | CfRule::BelowAverage { dxf_id, .. }
            | CfRule::Top10 { dxf_id, .. }
            | CfRule::Bottom10 { dxf_id, .. }
            | CfRule::Formula { dxf_id, .. } => *dxf_id,
            _ => return Ok(None),
        };
        Ok(self.workbook.styles.dxfs.get(dxf_id as usize).cloned())
    }

    /// Adds a new CF rule to `sheet`, appended with priority = 1 + current max.
    /// Returns the assigned priority.
    pub fn add_conditional_formatting(
        &mut self,
        sheet: u32,
        range: &str,
        rule: CfRuleInput,
    ) -> Result<u32, String> {
        if parse_sqref(range).is_empty() {
            return Err(format!("Invalid conditional formatting range: '{range}'"));
        }
        // Formulas are stored internally in English regardless of the user's
        // active language. Translate before materializing the rule so an invalid
        // formula fails without creating an orphan dxf.
        let mut rule = rule;
        self.cf_rule_input_to_internal(&mut rule, sheet)?;
        let final_rule = self.cf_rule_from_input(rule);
        let ws = self.workbook.worksheet_mut(sheet)?;
        let priority = ws
            .conditional_formatting
            .iter()
            .map(|cf| cf.priority)
            .max()
            .map(|m| m + 1)
            .unwrap_or(1);
        ws.conditional_formatting.push(ConditionalFormatting {
            range: range.to_string(),
            cf_rule: final_rule,
            priority,
            kept: None,
        });
        Ok(priority)
    }

    /// Removes the CF rule at `index` from `sheet`.  Returns the removed rule.
    pub fn delete_conditional_formatting(
        &mut self,
        sheet: u32,
        index: usize,
    ) -> Result<crate::cf_types::ConditionalFormatting, String> {
        let ws = self.workbook.worksheet_mut(sheet)?;
        if index >= ws.conditional_formatting.len() {
            return Err(format!(
                "Conditional formatting index {index} out of bounds"
            ));
        }
        Ok(ws.conditional_formatting.remove(index))
    }

    /// Replaces the range and rule of the CF entry at `index` on `sheet`.
    /// The priority is preserved.  Returns the previous entry.
    pub fn update_conditional_formatting(
        &mut self,
        sheet: u32,
        index: usize,
        new_range: &str,
        new_rule: CfRuleInput,
    ) -> Result<ConditionalFormatting, String> {
        if parse_sqref(new_range).is_empty() {
            return Err(format!(
                "Invalid conditional formatting range: '{new_range}'"
            ));
        }
        // Formulas are stored internally in English regardless of the user's
        // active language. Translate before materializing the rule so an invalid
        // formula fails without creating an orphan dxf.
        let mut new_rule = new_rule;
        self.cf_rule_input_to_internal(&mut new_rule, sheet)?;
        let final_rule = self.cf_rule_from_input(new_rule);
        let ws = self.workbook.worksheet_mut(sheet)?;
        if index >= ws.conditional_formatting.len() {
            return Err(format!(
                "Conditional formatting index {index} out of bounds"
            ));
        }
        let old = ws.conditional_formatting[index].clone();
        ws.conditional_formatting[index].range = new_range.to_string();
        ws.conditional_formatting[index].cf_rule = final_rule;
        Ok(old)
    }

    /// Raises the priority of the CF rule at `index` on `sheet`.
    ///
    /// In IronCalc a higher priority *number* means higher priority. Raising a
    /// rule swaps its priority with the rule that has the next-higher priority
    /// number (the closest rule above it). If the rule is already the
    /// highest-priority one, this is a no-op.
    pub fn raise_conditional_formatting_priority(
        &mut self,
        sheet: u32,
        index: usize,
    ) -> Result<(), String> {
        let ws = self.workbook.worksheet_mut(sheet)?;
        if index >= ws.conditional_formatting.len() {
            return Err(format!(
                "Conditional formatting index {index} out of bounds"
            ));
        }
        let current = ws.conditional_formatting[index].priority;
        // The neighbour is the rule with the smallest priority strictly greater
        // than `current`.
        let neighbour = ws
            .conditional_formatting
            .iter()
            .enumerate()
            .filter(|(_, cf)| cf.priority > current)
            .min_by_key(|(_, cf)| cf.priority)
            .map(|(i, _)| i);
        if let Some(j) = neighbour {
            let other = ws.conditional_formatting[j].priority;
            ws.conditional_formatting[j].priority = current;
            ws.conditional_formatting[index].priority = other;
        }
        Ok(())
    }

    /// Lowers the priority of the CF rule at `index` on `sheet`.
    ///
    /// In IronCalc a higher priority *number* means higher priority. Lowering a
    /// rule swaps its priority with the rule that has the next-lower priority
    /// number (the closest rule below it). If the rule is already the
    /// lowest-priority one, this is a no-op.
    pub fn lower_conditional_formatting_priority(
        &mut self,
        sheet: u32,
        index: usize,
    ) -> Result<(), String> {
        let ws = self.workbook.worksheet_mut(sheet)?;
        if index >= ws.conditional_formatting.len() {
            return Err(format!(
                "Conditional formatting index {index} out of bounds"
            ));
        }
        let current = ws.conditional_formatting[index].priority;
        // The neighbour is the rule with the largest priority strictly less than
        // `current`.
        let neighbour = ws
            .conditional_formatting
            .iter()
            .enumerate()
            .filter(|(_, cf)| cf.priority < current)
            .max_by_key(|(_, cf)| cf.priority)
            .map(|(i, _)| i);
        if let Some(j) = neighbour {
            let other = ws.conditional_formatting[j].priority;
            ws.conditional_formatting[j].priority = current;
            ws.conditional_formatting[index].priority = other;
        }
        Ok(())
    }

    /// Inserts a CF entry at `index` without modifying priority (used for undo/redo).
    pub(crate) fn insert_conditional_formatting_at(
        &mut self,
        sheet: u32,
        index: usize,
        cf: crate::cf_types::ConditionalFormatting,
    ) -> Result<(), String> {
        let ws = self.workbook.worksheet_mut(sheet)?;
        if index > ws.conditional_formatting.len() {
            return Err(format!(
                "Conditional formatting index {index} out of bounds"
            ));
        }
        ws.conditional_formatting.insert(index, cf);
        Ok(())
    }
}
