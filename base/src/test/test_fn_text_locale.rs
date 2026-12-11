#![allow(clippy::unwrap_used)]

use crate::Model;

fn german_model<'a>() -> Model<'a> {
    Model::new_empty("model", "de", "UTC", "de").unwrap()
}

#[test]
fn text_uses_locale_separators() {
    let mut model = german_model();
    model._set("A1", "1,5");
    model._set("A2", "1234567,891");
    model._set("B1", "=TEXT(A1;\"0,00\")");
    model._set("B2", "=TEXT(A2;\"#.##0,00\")");
    model._set("B3", "=TEXT(A1;\"0,0%\")");
    // Literal text is not touched
    model._set("B4", "=TEXT(A1;\"0,0\"\" a.b,c\"\"\")");
    model.evaluate();

    assert_eq!(model._get_text("B1"), "1,50");
    assert_eq!(model._get_text("B2"), "1.234.567,89");
    assert_eq!(model._get_text("B3"), "150,0%");
    assert_eq!(model._get_text("B4"), "1,5 a.b,c");
}

#[test]
fn text_date_format_keeps_its_dots() {
    let mut model = german_model();
    // 10 December 2026
    model._set("A1", "46366");
    model._set("B1", "=TEXT(A1;\"dd.mm.yyyy\")");
    model.evaluate();
    assert_eq!(model._get_text("B1"), "10.12.2026");
}

#[test]
fn text_english_is_unchanged() {
    let mut model = Model::new_empty("model", "en", "UTC", "en").unwrap();
    model._set("A1", "1234.5");
    model._set("B1", "=TEXT(A1,\"#,##0.00\")");
    model.evaluate();
    assert_eq!(model._get_text("B1"), "1,234.50");
}
