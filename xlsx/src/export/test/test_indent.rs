use ironcalc_base::expressions::types::Area;
use ironcalc_base::UserModel;

use super::util::{part, roundtrip, save_bytes};

#[test]
fn indent_round_trips() {
    let mut m = UserModel::new_empty("m", "en", "UTC", "en").unwrap();
    m.set_user_input(0, 1, 1, "x").unwrap();
    let a = |row| Area {
        sheet: 0,
        row,
        column: 1,
        width: 1,
        height: 1,
    };
    m.update_range_style(&a(1), "alignment.indent", "5")
        .unwrap();
    m.update_range_style(&a(2), "alignment.horizontal", "right")
        .unwrap();
    m.update_range_style(&a(2), "alignment.indent", "15")
        .unwrap();
    let bytes = save_bytes(m.get_model());
    let styles = part(&bytes, "xl/styles.xml");
    assert!(styles.contains(" indent=\"5\""), "{styles}");
    assert!(styles.contains(" indent=\"15\""), "{styles}");
    let again = roundtrip(m.get_model());
    let indent = |row| {
        again
            .get_style_for_cell(0, row, 1)
            .unwrap()
            .alignment
            .map(|a| a.indent)
            .unwrap_or(0)
    };
    assert_eq!((indent(1), indent(2), indent(3)), (5, 15, 0));
}
