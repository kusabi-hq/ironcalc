//! A worksheet's `<autoFilter>` and `<sortState>` (ECMA-376-1:2016 18.3.1.2 and 18.3.1.92).
//!
//! A table's own `<autoFilter>` is not read here: it stays with the table.

use ironcalc_base::types::{
    AutoFilter, CustomFilter, DateGroup, DateGrouping, DynamicFilterKind, FilterColumn,
    FilterCriteria, FilterOperator, SortCondition, SortState,
};

use super::xml::XmlNode;

fn flag(node: &XmlNode, name: &str) -> bool {
    matches!(node.attribute(name), Some("1") | Some("true"))
}

fn number<T: std::str::FromStr>(node: &XmlNode, name: &str) -> Option<T> {
    node.attribute(name).and_then(|v| v.parse().ok())
}

pub(crate) fn dynamic_kind(name: &str) -> Option<DynamicFilterKind> {
    use DynamicFilterKind::*;
    Some(match name {
        "aboveAverage" => AboveAverage,
        "belowAverage" => BelowAverage,
        "tomorrow" => Tomorrow,
        "today" => Today,
        "yesterday" => Yesterday,
        "nextWeek" => NextWeek,
        "thisWeek" => ThisWeek,
        "lastWeek" => LastWeek,
        "nextMonth" => NextMonth,
        "thisMonth" => ThisMonth,
        "lastMonth" => LastMonth,
        "nextQuarter" => NextQuarter,
        "thisQuarter" => ThisQuarter,
        "lastQuarter" => LastQuarter,
        "nextYear" => NextYear,
        "thisYear" => ThisYear,
        "lastYear" => LastYear,
        "yearToDate" => YearToDate,
        _ => {
            let (kind, n) = name.split_at(1);
            let n: u8 = n.parse().ok()?;
            match kind {
                "Q" if (1..=4).contains(&n) => Quarter(n),
                "M" if (1..=12).contains(&n) => Month(n),
                _ => return None,
            }
        }
    })
}

fn operator(name: &str) -> FilterOperator {
    match name {
        "lessThan" => FilterOperator::LessThan,
        "lessThanOrEqual" => FilterOperator::LessThanOrEqual,
        "notEqual" => FilterOperator::NotEqual,
        "greaterThanOrEqual" => FilterOperator::GreaterThanOrEqual,
        "greaterThan" => FilterOperator::GreaterThan,
        _ => FilterOperator::Equal,
    }
}

fn custom(node: &XmlNode) -> CustomFilter {
    CustomFilter {
        operator: operator(node.attribute("operator").unwrap_or("equal")),
        value: node.attribute("val").unwrap_or("").to_string(),
    }
}

fn grouping(name: &str) -> DateGrouping {
    match name {
        "month" => DateGrouping::Month,
        "day" => DateGrouping::Day,
        "hour" => DateGrouping::Hour,
        "minute" => DateGrouping::Minute,
        "second" => DateGrouping::Second,
        _ => DateGrouping::Year,
    }
}

fn filter_column(node: &XmlNode) -> Option<FilterColumn> {
    let column_id: u32 = number(node, "colId")?;
    let mut criteria = None;
    let mut extension_xml = None;
    for child in node.children() {
        match child.name() {
            "filters" => {
                let mut values = Vec::new();
                let mut date_groups = Vec::new();
                for item in child.children() {
                    match item.name() {
                        "filter" => values.push(item.attribute("val").unwrap_or("").to_string()),
                        "dateGroupItem" => date_groups.push(DateGroup {
                            year: number(item, "year").unwrap_or(0),
                            month: number(item, "month"),
                            day: number(item, "day"),
                            hour: number(item, "hour"),
                            minute: number(item, "minute"),
                            second: number(item, "second"),
                            grouping: grouping(item.attribute("dateTimeGrouping").unwrap_or("")),
                        }),
                        _ => {}
                    }
                }
                criteria = Some(FilterCriteria::Values {
                    values,
                    blank: flag(child, "blank"),
                    date_groups,
                });
            }
            "customFilters" => {
                let mut conditions = child.children().filter(|n| n.has_tag_name("customFilter"));
                if let Some(first) = conditions.next() {
                    let second = conditions.next().map(|n| (flag(child, "and"), custom(n)));
                    criteria = Some(FilterCriteria::Custom {
                        first: custom(first),
                        second,
                    });
                }
            }
            "top10" => {
                criteria = Some(FilterCriteria::Top10 {
                    top: child
                        .attribute("top")
                        .map(|_| flag(child, "top"))
                        .unwrap_or(true),
                    percent: flag(child, "percent"),
                    value: number(child, "val").unwrap_or(10.0),
                });
            }
            "dynamicFilter" => {
                if let Some(kind) = child.attribute("type").and_then(dynamic_kind) {
                    criteria = Some(FilterCriteria::Dynamic {
                        kind,
                        value: number(child, "val"),
                        max_value: number(child, "maxVal"),
                    });
                }
            }
            "colorFilter" => {
                criteria = Some(FilterCriteria::Color {
                    cell_color: child
                        .attribute("cellColor")
                        .map(|_| flag(child, "cellColor"))
                        .unwrap_or(true),
                    dxf_id: number(child, "dxfId"),
                });
            }
            "iconFilter" => extension_xml = Some(child.to_xml(&[])),
            _ => {}
        }
    }
    Some(FilterColumn {
        column_id,
        hidden_button: flag(node, "hiddenButton"),
        criteria,
        extension_xml,
    })
}

pub(crate) fn load_sort_state(node: &XmlNode) -> SortState {
    SortState {
        reference: node.attribute("ref").unwrap_or("").to_string(),
        column_sort: flag(node, "columnSort"),
        case_sensitive: flag(node, "caseSensitive"),
        conditions: node
            .children()
            .filter(|n| n.has_tag_name("sortCondition"))
            .map(|c| SortCondition {
                reference: c.attribute("ref").unwrap_or("").to_string(),
                descending: flag(c, "descending"),
                sort_by: c.attribute("sortBy").unwrap_or("value").to_string(),
                custom_list: c.attribute("customList").map(str::to_string),
                dxf_id: number(c, "dxfId"),
                icon_set: c.attribute("iconSet").map(str::to_string),
                icon_id: number(c, "iconId"),
            })
            .collect(),
        extension_xml: node.attribute("sortMethod").map(str::to_string),
    }
}

/// The filter and the sort state of a worksheet (its direct children only)
pub(crate) fn load_filters(ws: &XmlNode) -> (Option<AutoFilter>, Option<SortState>) {
    let auto_filter = ws
        .children()
        .find(|n| n.has_tag_name("autoFilter"))
        .map(|node| AutoFilter {
            reference: node.attribute("ref").unwrap_or("").to_string(),
            columns: node
                .children()
                .filter(|n| n.has_tag_name("filterColumn"))
                .filter_map(filter_column)
                .collect(),
            sort_state: node
                .children()
                .find(|n| n.has_tag_name("sortState"))
                .map(load_sort_state),
            extension_xml: None,
        })
        .filter(|f| !f.reference.is_empty());
    let sort_state = ws
        .children()
        .find(|n| n.has_tag_name("sortState"))
        .map(load_sort_state);
    (auto_filter, sort_state)
}
