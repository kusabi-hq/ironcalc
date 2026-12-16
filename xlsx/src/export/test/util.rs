#![allow(dead_code)]
//! Helpers for the round trip tests

use std::io::{Cursor, Read};

use ironcalc_base::Model;

use crate::export::save_xlsx_to_writer;
use crate::import::{load_from_xlsx, load_from_xlsx_bytes};

/// The directory of Hanare's xlsx fixtures: `HANARE_XLSX_FIXTURES` or the checkout next to this one
pub fn fixtures_dir() -> Option<std::path::PathBuf> {
    let dir = match std::env::var("HANARE_XLSX_FIXTURES") {
        Ok(dir) => std::path::PathBuf::from(dir),
        Err(_) => std::path::PathBuf::from(
            "/Users/connormehlich/Documents/GitHub/hanare/e2e/fixtures/xlsx",
        ),
    };
    dir.is_dir().then_some(dir)
}

pub fn save_bytes(model: &Model) -> Vec<u8> {
    save_xlsx_to_writer(model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner()
}

pub fn roundtrip<'a>(model: &Model) -> Model<'a> {
    let bytes = save_bytes(model);
    let workbook = load_from_xlsx_bytes(&bytes, "model", "en", "UTC").unwrap();
    Model::from_workbook(workbook, "en").unwrap()
}

pub fn load_fixture<'a>(name: &str) -> Option<Model<'a>> {
    let dir = fixtures_dir()?;
    let path = dir.join(name);
    Some(load_from_xlsx(path.to_str().unwrap(), "en", "UTC", "en").unwrap())
}

/// The text of a part of an xlsx file
pub fn part(bytes: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut file = archive.by_name(name).unwrap();
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    text
}
