//! The text of the `<cfRule>` elements of a worksheet, as the file has it.
//!
//! The worksheet is read as a tree that keeps no prefixes and no namespaces, which is not enough
//! to write back what the fork does not model. This keeps those elements as they are, by their
//! depth: `worksheet/conditionalFormatting/cfRule` and
//! `worksheet/extLst/ext/conditionalFormattings/conditionalFormatting/cfRule` (the x14 ones).

use quick_xml::events::Event;
use quick_xml::Writer;

use crate::error::XlsxError;

/// The depth of a `cfRule` of the main part, and of one in the extension list
const MAIN_DEPTH: usize = 3;
const X14_DEPTH: usize = 6;

#[derive(Default)]
pub(super) struct CfRuleText {
    depth: usize,
    current: Option<(Writer<Vec<u8>>, usize)>,
    /// The `<cfRule>` elements of the main part, in document order
    pub(super) main: Vec<String>,
    /// The `<x14:cfRule>` elements, in document order
    pub(super) x14: Vec<String>,
}

fn is_cf_rule(name: &str) -> bool {
    name == "cfRule" || name.ends_with(":cfRule")
}

impl CfRuleText {
    pub(super) fn feed(&mut self, event: &Event) -> Result<(), XlsxError> {
        match event {
            Event::Start(element) => {
                self.depth += 1;
                if self.current.is_none()
                    && (self.depth == MAIN_DEPTH || self.depth == X14_DEPTH)
                    && is_cf_rule(element.name().as_ref())
                {
                    self.current = Some((Writer::new(Vec::new()), self.depth));
                }
                self.write(event)?;
            }
            Event::Empty(element) => {
                let depth = self.depth + 1;
                if self.current.is_none()
                    && (depth == MAIN_DEPTH || depth == X14_DEPTH)
                    && is_cf_rule(element.name().as_ref())
                {
                    let mut writer = Writer::new(Vec::new());
                    writer
                        .write_event(event.clone())
                        .map_err(|e| XlsxError::Xml(e.to_string()))?;
                    self.finish(writer, depth);
                } else {
                    self.write(event)?;
                }
            }
            Event::End(_) => {
                self.write(event)?;
                if let Some((_, depth)) = &self.current {
                    if *depth == self.depth {
                        if let Some((writer, depth)) = self.current.take() {
                            self.finish(writer, depth);
                        }
                    }
                }
                self.depth = self.depth.saturating_sub(1);
            }
            _ => self.write(event)?,
        }
        Ok(())
    }

    fn write(&mut self, event: &Event) -> Result<(), XlsxError> {
        if let Some((writer, _)) = &mut self.current {
            writer
                .write_event(event.clone())
                .map_err(|e| XlsxError::Xml(e.to_string()))?;
        }
        Ok(())
    }

    fn finish(&mut self, writer: Writer<Vec<u8>>, depth: usize) {
        let text = String::from_utf8_lossy(&writer.into_inner()).to_string();
        if depth == MAIN_DEPTH {
            self.main.push(text);
        } else {
            self.x14.push(text);
        }
    }
}
