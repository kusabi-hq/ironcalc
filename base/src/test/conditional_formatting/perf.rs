//! Timings of the conditional formatting targets of the Sangi plan. Run in release:
//! `cargo test --release -p ironcalc_base cf_perf -- --ignored --nocapture`

#![allow(clippy::print_stdout)]

use std::time::Instant;

use crate::{
    cf_types::{CfRuleInput, Cfvo, ColorScaleThreshold, ValueOperator},
    types::{Color, Dxf},
    UserModel,
};

const ROWS: i32 = 100_000;
const COLUMNS: i32 = 20;

fn rss_mb() -> f64 {
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<f64>()
        .unwrap_or(0.0)
        / 1024.0
}

fn scale() -> CfRuleInput {
    CfRuleInput::ColorScale {
        thresholds: vec![
            ColorScaleThreshold {
                cfvo: Cfvo::Min,
                color: Color::Rgb("#FF0000".to_string()),
            },
            ColorScaleThreshold {
                cfvo: Cfvo::Max,
                color: Color::Rgb("#00FF00".to_string()),
            },
        ],
    }
}

fn model() -> UserModel<'static> {
    let mut m = UserModel::new_empty("m", "en", "UTC", "en").unwrap();
    let t = Instant::now();
    m.pause_evaluation();
    for r in 1..=ROWS {
        for c in 1..=COLUMNS {
            m.set_user_input(0, r, c, &((r * 31 + c * 7) % 1000).to_string())
                .unwrap();
        }
    }
    m.resume_evaluation();
    m.evaluate();
    println!("fill {ROWS}x{COLUMNS}: {:?}", t.elapsed());
    m
}

/// Draws a screen: 50 rows by 20 columns
fn frame(m: &UserModel, top: i32) -> std::time::Duration {
    let t = Instant::now();
    for r in top..top + 50 {
        for c in 1..=COLUMNS {
            let _ = m.get_model().get_extended_style_for_cell(0, r, c).unwrap();
        }
    }
    t.elapsed()
}

#[test]
#[ignore]
fn cf_perf() {
    let mut m = model();
    let base = rss_mb();

    let t = Instant::now();
    m.add_conditional_formatting(0, "A1:A100000", scale())
        .unwrap();
    println!(
        "colour scale on one column of {ROWS} rows, added: {:?}",
        t.elapsed()
    );

    let t = Instant::now();
    m.set_user_input(0, 500, 1, "123456").unwrap();
    println!("change a cell under that rule: {:?}", t.elapsed());
    let t = Instant::now();
    m.set_user_input(0, 500, 5, "777").unwrap();
    println!("change a cell outside every rule: {:?}", t.elapsed());

    let t = Instant::now();
    m.add_conditional_formatting(0, "A1:T100000", scale())
        .unwrap();
    println!(
        "colour scale on all {} cells, added: {:?}",
        ROWS * COLUMNS,
        t.elapsed()
    );
    println!("memory added: {:.0} MB", rss_mb() - base);

    let t = Instant::now();
    m.set_user_input(0, 501, 2, "5").unwrap();
    println!("change a cell under the 2M rule: {:?}", t.elapsed());

    // Three rules over the 2,000,000 cells
    m.add_conditional_formatting(
        0,
        "A1:T100000",
        CfRuleInput::CellIs {
            operator: ValueOperator::GreaterThan,
            formula: "500".to_string(),
            formula2: None,
            format: Dxf::default(),
            stop_if_true: false,
        },
    )
    .unwrap();
    m.add_conditional_formatting(
        0,
        "A1:T100000",
        CfRuleInput::DataBar {
            min: None,
            max: None,
            positive_color: Color::Rgb("#0000FF".to_string()),
            negative_color: Color::Rgb("#FF0000".to_string()),
            is_gradient: true,
            show_value: true,
        },
    )
    .unwrap();
    println!(
        "memory with three rules over 2M cells: {:.0} MB more",
        rss_mb() - base
    );
    let mut frames: Vec<_> = (0..200).map(|i| frame(&m, 1 + i * 400)).collect();
    frames.sort();
    println!(
        "screen of 1000 cells with three rules: median {:?} p95 {:?}",
        frames[100], frames[190]
    );
}
