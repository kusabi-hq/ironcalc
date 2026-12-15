#![allow(clippy::unwrap_used)]

//! Diffs queued by older versions must still decode: the variants of `Diff` are
//! only ever added at the end of the enum.

use bitcode::{decode, encode};

use crate::user_model::history::{Diff, DiffType, QueueDiffs};

fn old_queue() -> Vec<QueueDiffs> {
    vec![
        QueueDiffs {
            r#type: DiffType::Redo,
            list: vec![
                Diff::SetRowHidden {
                    sheet: 0,
                    row: 7,
                    new_value: true,
                    old_value: false,
                },
                Diff::SetFrozenRowsCount {
                    sheet: 0,
                    new_value: 3,
                    old_value: 0,
                },
            ],
        },
        QueueDiffs {
            r#type: DiffType::Undo,
            list: vec![
                Diff::InsertRows {
                    sheet: 1,
                    row: 5,
                    count: 2,
                },
                Diff::RestoreFormulas {
                    cells: vec![],
                    names: vec![],
                },
            ],
        },
    ]
}

/// The bytes of `old_queue()` as the version before the sort and filter diffs encoded them
const GOLDEN: [u8; 28] = [
    2, 1, 2, 2, 10, 20, 15, 47, 4, 0, 4, 7, 1, 0, 4, 1, 4, 5, 4, 2, 4, 0, 4, 3, 4, 0, 0, 0,
];

#[test]
fn old_bytes_still_decode_and_encode_the_same() {
    assert_eq!(encode(&old_queue()), GOLDEN);
    let decoded: Vec<QueueDiffs> = decode(&GOLDEN).unwrap();
    assert_eq!(decoded.len(), 2);
    assert!(matches!(decoded[0].r#type, DiffType::Redo));
    assert!(matches!(
        decoded[0].list[0],
        Diff::SetRowHidden {
            sheet: 0,
            row: 7,
            new_value: true,
            old_value: false
        }
    ));
    assert!(matches!(decoded[1].r#type, DiffType::Undo));
    assert!(matches!(
        decoded[1].list[1],
        Diff::RestoreFormulas { .. }
    ));
    assert_eq!(encode(&decoded), GOLDEN);
}
