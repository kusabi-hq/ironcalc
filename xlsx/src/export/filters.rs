//! A worksheet's `<autoFilter>` and `<sortState>`, in the order of `CT_Worksheet`: after
//! `sheetProtection` and before `mergeCells`.

use ironcalc_base::types::{
    AutoFilter, CustomFilter, DateGrouping, DynamicFilterKind, FilterColumn, FilterCriteria,
    FilterOperator, SortState, Worksheet,
};

use super::escape::escape_xml;

fn operator(op: FilterOperator) -> &'static str {
    match op {
        FilterOperator::Equal => "equal",
        FilterOperator::LessThan => "lessThan",
        FilterOperator::LessThanOrEqual => "lessThanOrEqual",
        FilterOperator::NotEqual => "notEqual",
        FilterOperator::GreaterThanOrEqual => "greaterThanOrEqual",
        FilterOperator::GreaterThan => "greaterThan",
    }
}

fn dynamic_name(kind: DynamicFilterKind) -> String {
    use DynamicFilterKind::*;
    match kind {
        AboveAverage => "aboveAverage".into(),
        BelowAverage => "belowAverage".into(),
        Tomorrow => "tomorrow".into(),
        Today => "today".into(),
        Yesterday => "yesterday".into(),
        NextWeek => "nextWeek".into(),
        ThisWeek => "thisWeek".into(),
        LastWeek => "lastWeek".into(),
        NextMonth => "nextMonth".into(),
        ThisMonth => "thisMonth".into(),
        LastMonth => "lastMonth".into(),
        NextQuarter => "nextQuarter".into(),
        ThisQuarter => "thisQuarter".into(),
        LastQuarter => "lastQuarter".into(),
        NextYear => "nextYear".into(),
        ThisYear => "thisYear".into(),
        LastYear => "lastYear".into(),
        YearToDate => "yearToDate".into(),
        Quarter(n) => format!("Q{n}"),
        Month(n) => format!("M{n}"),
    }
}

fn custom(c: &CustomFilter) -> String {
    let op = if c.operator == FilterOperator::Equal {
        String::new()
    } else {
        format!(" operator=\"{}\"", operator(c.operator))
    };
    format!("<customFilter{op} val=\"{}\"/>", escape_xml(&c.value))
}

fn column_xml(column: &FilterColumn) -> String {
    let hidden = if column.hidden_button {
        " hiddenButton=\"1\""
    } else {
        ""
    };
    let mut inner = String::new();
    match &column.criteria {
        None => {}
        Some(FilterCriteria::Values {
            values,
            blank,
            date_groups,
        }) => {
            let blank = if *blank { " blank=\"1\"" } else { "" };
            inner.push_str(&format!("<filters{blank}>"));
            for v in values {
                inner.push_str(&format!("<filter val=\"{}\"/>", escape_xml(v)));
            }
            for g in date_groups {
                let mut attrs = format!("year=\"{}\"", g.year);
                for (name, value) in [
                    ("month", g.month),
                    ("day", g.day),
                    ("hour", g.hour),
                    ("minute", g.minute),
                    ("second", g.second),
                ] {
                    if let Some(v) = value {
                        attrs.push_str(&format!(" {name}=\"{v}\""));
                    }
                }
                let grouping = match g.grouping {
                    DateGrouping::Year => "year",
                    DateGrouping::Month => "month",
                    DateGrouping::Day => "day",
                    DateGrouping::Hour => "hour",
                    DateGrouping::Minute => "minute",
                    DateGrouping::Second => "second",
                };
                inner.push_str(&format!(
                    "<dateGroupItem {attrs} dateTimeGrouping=\"{grouping}\"/>"
                ));
            }
            inner.push_str("</filters>");
        }
        Some(FilterCriteria::Custom { first, second }) => match second {
            None => inner.push_str(&format!("<customFilters>{}</customFilters>", custom(first))),
            Some((and, second)) => {
                let and = if *and { " and=\"1\"" } else { "" };
                inner.push_str(&format!(
                    "<customFilters{and}>{}{}</customFilters>",
                    custom(first),
                    custom(second)
                ));
            }
        },
        Some(FilterCriteria::Top10 {
            top,
            percent,
            value,
        }) => {
            let top = if *top { "" } else { " top=\"0\"" };
            let percent = if *percent { " percent=\"1\"" } else { "" };
            inner.push_str(&format!("<top10{top}{percent} val=\"{value}\"/>"));
        }
        Some(FilterCriteria::Dynamic {
            kind,
            value,
            max_value,
        }) => {
            let mut attrs = format!("type=\"{}\"", dynamic_name(*kind));
            if let Some(v) = value {
                attrs.push_str(&format!(" val=\"{v}\""));
            }
            if let Some(v) = max_value {
                attrs.push_str(&format!(" maxVal=\"{v}\""));
            }
            inner.push_str(&format!("<dynamicFilter {attrs}/>"));
        }
        Some(FilterCriteria::Color { cell_color, dxf_id }) => {
            let cell = if *cell_color { "" } else { " cellColor=\"0\"" };
            let dxf = dxf_id
                .map(|d| format!(" dxfId=\"{d}\""))
                .unwrap_or_default();
            inner.push_str(&format!("<colorFilter{dxf}{cell}/>"));
        }
    }
    if let Some(x) = &column.extension_xml {
        inner.push_str(x);
    }
    if inner.is_empty() {
        format!("<filterColumn colId=\"{}\"{hidden}/>", column.column_id)
    } else {
        format!(
            "<filterColumn colId=\"{}\"{hidden}>{inner}</filterColumn>",
            column.column_id
        )
    }
}

fn sort_state_xml(state: &SortState) -> String {
    let mut attrs = format!("ref=\"{}\"", escape_xml(&state.reference));
    if state.column_sort {
        attrs.push_str(" columnSort=\"1\"");
    }
    if state.case_sensitive {
        attrs.push_str(" caseSensitive=\"1\"");
    }
    if let Some(m) = &state.extension_xml {
        attrs.push_str(&format!(" sortMethod=\"{}\"", escape_xml(m)));
    }
    let mut inner = String::new();
    for c in &state.conditions {
        let mut a = format!("ref=\"{}\"", escape_xml(&c.reference));
        if c.descending {
            a.push_str(" descending=\"1\"");
        }
        if c.sort_by != "value" {
            a.push_str(&format!(" sortBy=\"{}\"", escape_xml(&c.sort_by)));
        }
        if let Some(l) = &c.custom_list {
            a.push_str(&format!(" customList=\"{}\"", escape_xml(l)));
        }
        if let Some(d) = c.dxf_id {
            a.push_str(&format!(" dxfId=\"{d}\""));
        }
        if let Some(s) = &c.icon_set {
            a.push_str(&format!(" iconSet=\"{}\"", escape_xml(s)));
        }
        if let Some(i) = c.icon_id {
            a.push_str(&format!(" iconId=\"{i}\""));
        }
        inner.push_str(&format!("<sortCondition {a}/>"));
    }
    if inner.is_empty() {
        format!("<sortState {attrs}/>")
    } else {
        format!("<sortState {attrs}>{inner}</sortState>")
    }
}

fn auto_filter_xml(filter: &AutoFilter) -> String {
    let mut inner: String = filter.columns.iter().map(column_xml).collect();
    if let Some(state) = &filter.sort_state {
        inner.push_str(&sort_state_xml(state));
    }
    let reference = escape_xml(&filter.reference);
    if inner.is_empty() {
        format!("<autoFilter ref=\"{reference}\"/>")
    } else {
        format!("<autoFilter ref=\"{reference}\">{inner}</autoFilter>")
    }
}

/// `<autoFilter>` and `<sortState>` of a worksheet, or nothing
pub(crate) fn get_filters_xml(worksheet: &Worksheet) -> String {
    let mut xml = String::new();
    if let Some(filter) = &worksheet.auto_filter {
        xml.push_str(&auto_filter_xml(filter));
    }
    if let Some(state) = &worksheet.sort_state {
        xml.push_str(&sort_state_xml(state));
    }
    xml
}

/// The absolute form of the filter's range for `_xlnm._FilterDatabase`: `Sheet1!$A$1:$D$20`
pub(crate) fn filter_database_reference(sheet_name: &str, reference: &str) -> String {
    let absolute: Vec<String> = reference
        .split(':')
        .map(|part| {
            let mut out = String::from("$");
            let mut in_row = false;
            for ch in part.chars().filter(|c| *c != '$') {
                if ch.is_ascii_digit() && !in_row {
                    out.push('$');
                    in_row = true;
                }
                out.push(ch);
            }
            out
        })
        .collect();
    let name = if sheet_name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        sheet_name.to_string()
    } else {
        format!("'{}'", sheet_name.replace('\'', "''"))
    };
    format!("{name}!{}", absolute.join(":"))
}
