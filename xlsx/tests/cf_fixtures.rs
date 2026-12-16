//! The conditional formats of every fixture that has rules, as a hash of what each cell
//! shows, so a change in how the rules are evaluated cannot go unnoticed.
//!
//! Rules that depend on today's date are left out. `CF_WRITE=1 cargo test --test cf_fixtures`
//! writes the expected hashes.

#![allow(clippy::unwrap_used)]

use ironcalc::import::load_from_xlsx;
use ironcalc_base::cf_types::CfRule;

const HASHES: &str = "tests/cf_fixture_hashes.txt";

fn fixtures() -> Vec<(String, String)> {
    let mut list = vec![];
    for name in [
        "example.xlsx",
        "conditional_formatting/cf_tests.xlsx",
        "templates/weekly_timesheet.xlsx",
        "templates/wordle.xlsx",
        "templates/event_calendar.xlsx",
        "templates/gantt_project_tracker.xlsx",
        "templates/crossword.xlsx",
        "templates/yearly_calendar.xlsx",
        "templates/travel_expenses_tracker.xlsx",
        "calc_tests/STATISTICAL/BINOM.xlsx",
    ] {
        list.push((name.to_string(), format!("tests/{name}")));
    }
    let dir = std::env::var("HANARE_XLSX_FIXTURES").unwrap_or(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../hanare/e2e/fixtures/xlsx"
        )
        .to_string(),
    );
    for name in [
        "calc_BINOM_cf.xlsx",
        "cf_tests.xlsx",
        "template_crossword.xlsx",
        "template_event_calendar.xlsx",
        "template_gantt_project_tracker.xlsx",
        "template_travel_expenses_tracker.xlsx",
        "template_weekly_timesheet.xlsx",
        "template_wordle.xlsx",
        "template_yearly_calendar.xlsx",
    ] {
        let path = format!("{dir}/{name}");
        if std::path::Path::new(&path).exists() {
            list.push((format!("hanare/{name}"), path));
        }
    }
    list
}

fn fnv(hash: &mut u64, text: &str) {
    for b in text.bytes() {
        *hash ^= b as u64;
        *hash = hash.wrapping_mul(0x100000001b3);
    }
}

fn snapshot(path: &str) -> String {
    let mut model = load_from_xlsx(path, "en", "UTC", "en").unwrap();
    for ws in model.workbook.worksheets.iter_mut() {
        ws.conditional_formatting
            .retain(|cf| !matches!(cf.cf_rule, CfRule::TimePeriod { .. }));
    }
    model.evaluate();
    let mut hash = 0xcbf29ce484222325u64;
    let mut styled = 0;
    for sheet in 0..model.workbook.worksheets.len() as u32 {
        for row in 1..=300 {
            for column in 1..=60 {
                let e = model
                    .get_extended_style_for_cell(sheet, row, column)
                    .unwrap();
                if e.icon.is_some() || e.data_bar.is_some() || e.rating.is_some() {
                    styled += 1;
                }
                fnv(&mut hash, &format!("{sheet} {row} {column} {e:?}"));
            }
        }
    }
    format!("{hash:016x} decorated={styled}")
}

#[test]
fn rules_show_what_they_showed() {
    let mut out = String::new();
    for (name, path) in fixtures() {
        out.push_str(&format!("{name} {}\n", snapshot(&path)));
    }
    if std::env::var("CF_WRITE").is_ok() {
        std::fs::write(HASHES, &out).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(HASHES).unwrap();
    for line in out.lines() {
        let name = line.split(' ').next().unwrap();
        if name.starts_with("hanare/") && !expected.contains(name) {
            continue;
        }
        assert!(
            expected.contains(line),
            "changed: {line}\nexpected:\n{expected}"
        );
    }
}
