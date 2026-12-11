//! The parts a worksheet relates to besides its hyperlinks: its comments, with
//! the VML drawing Excel shows them with, and its tables.

use ironcalc_base::expressions::utils::{column_to_number, number_to_column};
use ironcalc_base::types::{Comment, Link, Table, Workbook, Worksheet};

use super::escape::escape_xml;
use super::xml_constants::XML_DECLARATION;

const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The parts of one worksheet and the relationship ids it refers to them by
#[derive(Default)]
pub(crate) struct SheetParts {
    /// The number of the comments part and of its VML drawing, if the sheet has comments
    pub(crate) comments: Option<usize>,
    /// The number of each table part of the sheet
    pub(crate) tables: Vec<usize>,
    /// The number of relationships to external hyperlinks, which come first
    hyperlinks: usize,
}

impl SheetParts {
    /// The relationship id of the VML drawing of the comments
    pub(crate) fn legacy_drawing_id(&self) -> Option<String> {
        self.comments.map(|_| format!("rId{}", self.hyperlinks + 2))
    }

    /// The relationship ids of the tables
    pub(crate) fn table_ids(&self) -> Vec<String> {
        let first = self.hyperlinks + if self.comments.is_some() { 3 } else { 1 };
        (0..self.tables.len())
            .map(|i| format!("rId{}", first + i))
            .collect()
    }

    /// The relationships of the parts, after those of the hyperlinks
    pub(crate) fn relationships(&self) -> Vec<String> {
        let mut relationships = Vec::new();
        if let Some(n) = self.comments {
            relationships.push(format!(
                "<Relationship Id=\"rId{}\" Type=\"{RELATIONSHIPS}/comments\" Target=\"../comments{n}.xml\"/>",
                self.hyperlinks + 1
            ));
            relationships.push(format!(
                "<Relationship Id=\"rId{}\" Type=\"{RELATIONSHIPS}/vmlDrawing\" Target=\"../drawings/vmlDrawing{n}.vml\"/>",
                self.hyperlinks + 2
            ));
        }
        for (id, n) in self.table_ids().iter().zip(&self.tables) {
            relationships.push(format!(
                "<Relationship Id=\"{id}\" Type=\"{RELATIONSHIPS}/table\" Target=\"../tables/table{n}.xml\"/>"
            ));
        }
        relationships
    }
}

/// The tables of the workbook in a stable order: by sheet, then by name
pub(crate) fn sorted_tables(workbook: &Workbook) -> Vec<&Table> {
    let mut tables: Vec<&Table> = workbook.tables.values().collect();
    let sheet_index = |table: &Table| {
        workbook
            .worksheets
            .iter()
            .position(|ws| ws.name == table.sheet_name)
            .unwrap_or(usize::MAX)
    };
    tables.sort_by(|a, b| (sheet_index(a), &a.name).cmp(&(sheet_index(b), &b.name)));
    tables
}

/// The parts of every worksheet, numbered across the workbook
pub(crate) fn get_sheet_parts(workbook: &Workbook) -> Vec<SheetParts> {
    let tables = sorted_tables(workbook);
    let mut comments = 0;
    workbook
        .worksheets
        .iter()
        .map(|worksheet| {
            let hyperlinks = worksheet
                .links
                .values()
                .filter(|link| matches!(link, Link::External { .. }))
                .count();
            let comments = if worksheet.comments.is_empty() {
                None
            } else {
                comments += 1;
                Some(comments)
            };
            let tables = tables
                .iter()
                .enumerate()
                .filter(|(_, table)| table.sheet_name == worksheet.name)
                .map(|(index, _)| index + 1)
                .collect();
            SheetParts {
                comments,
                tables,
                hyperlinks,
            }
        })
        .collect()
}

/// `xl/commentsN.xml`
pub(crate) fn get_comments_xml(comments: &[Comment]) -> String {
    let mut authors: Vec<&str> = Vec::new();
    let mut list = String::new();
    for comment in comments {
        let author = comment.author_name.as_str();
        let author_id = match authors.iter().position(|a| *a == author) {
            Some(index) => index,
            None => {
                authors.push(author);
                authors.len() - 1
            }
        };
        list.push_str(&format!(
            "<comment ref=\"{}\" authorId=\"{author_id}\"><text><t xml:space=\"preserve\">{}</t></text></comment>",
            escape_xml(&comment.cell_ref),
            escape_xml(&comment.text)
        ));
    }
    let authors: String = authors
        .iter()
        .map(|author| format!("<author>{}</author>", escape_xml(author)))
        .collect();
    format!(
        "{XML_DECLARATION}\n<comments xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><authors>{authors}</authors><commentList>{list}</commentList></comments>"
    )
}

/// The row and column of a cell reference like `B3`
fn cell_position(reference: &str) -> Option<(i32, i32)> {
    let reference = reference.replace('$', "");
    let split = reference.find(|c: char| c.is_ascii_digit())?;
    let column = column_to_number(&reference[..split]).ok()?;
    let row = reference[split..].parse::<i32>().ok()?;
    Some((row, column))
}

/// `xl/drawings/vmlDrawingN.vml`: the note shapes Excel shows the comments of
/// sheet `n` in. They are hidden, of Excel's default size, next to their cell.
pub(crate) fn get_comments_vml(n: usize, comments: &[Comment]) -> String {
    let mut shapes = String::new();
    for (index, comment) in comments.iter().enumerate() {
        let Some((row, column)) = cell_position(&comment.cell_ref) else {
            continue;
        };
        // Zero-based, as VML counts
        let (row, column) = (row - 1, column - 1);
        let id = 1024 * n + index + 1;
        let anchor = format!(
            "{}, 15, {}, 10, {}, 15, {}, 4",
            column + 1,
            (row - 1).max(0),
            column + 3,
            row + 3
        );
        shapes.push_str(&format!(
            "<v:shape id=\"_x0000_s{id}\" type=\"#_x0000_t202\" style=\"position:absolute;margin-left:59.25pt;margin-top:1.5pt;width:108pt;height:59.25pt;z-index:{z};visibility:hidden\" fillcolor=\"#ffffe1\" o:insetmode=\"auto\">\
<v:fill color2=\"#ffffe1\"/><v:shadow on=\"t\" color=\"black\" obscured=\"t\"/><v:path o:connecttype=\"none\"/>\
<v:textbox style=\"mso-direction-alt:auto\"><div style=\"text-align:left\"></div></v:textbox>\
<x:ClientData ObjectType=\"Note\"><x:MoveWithCells/><x:SizeWithCells/><x:Anchor>{anchor}</x:Anchor><x:AutoFill>False</x:AutoFill><x:Row>{row}</x:Row><x:Column>{column}</x:Column></x:ClientData></v:shape>",
            z = index + 1
        ));
    }
    format!(
        "<xml xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\">\
<o:shapelayout v:ext=\"edit\"><o:idmap v:ext=\"edit\" data=\"{n}\"/></o:shapelayout>\
<v:shapetype id=\"_x0000_t202\" coordsize=\"21600,21600\" o:spt=\"202\" path=\"m,l,21600r21600,l21600,xe\"><v:stroke joinstyle=\"miter\"/><v:path gradientshapeok=\"t\" o:connecttype=\"rect\"/></v:shapetype>\
{shapes}</xml>"
    )
}

/// `xl/tables/tableN.xml`. The table's own formats (dxf ids) are not written:
/// they index the workbook's differential formats, which the export renumbers.
pub(crate) fn get_table_xml(id: usize, table: &Table) -> String {
    let reference = escape_xml(&table.reference);
    let mut attributes = format!(
        "id=\"{id}\" name=\"{}\" displayName=\"{}\" ref=\"{reference}\"",
        escape_xml(&table.name),
        escape_xml(&table.display_name)
    );
    if table.header_row_count != 1 {
        attributes.push_str(&format!(" headerRowCount=\"{}\"", table.header_row_count));
    }
    if table.totals_row_count > 0 {
        attributes.push_str(&format!(" totalsRowCount=\"{}\"", table.totals_row_count));
    } else {
        attributes.push_str(" totalsRowShown=\"0\"");
    }
    let auto_filter = if table.header_row_count > 0 {
        match auto_filter_reference(&table.reference, table.totals_row_count) {
            Some(reference) => format!("<autoFilter ref=\"{reference}\"/>"),
            None => String::new(),
        }
    } else {
        String::new()
    };
    let columns: String = table
        .columns
        .iter()
        .map(|column| {
            let mut xml = format!(
                "<tableColumn id=\"{}\" name=\"{}\"",
                column.id,
                escape_xml(&column.name)
            );
            if let Some(label) = &column.totals_row_label {
                xml.push_str(&format!(" totalsRowLabel=\"{}\"", escape_xml(label)));
            }
            if let Some(function) = &column.totals_row_function {
                xml.push_str(&format!(" totalsRowFunction=\"{}\"", escape_xml(function)));
            }
            xml.push_str("/>");
            xml
        })
        .collect();
    let style = &table.style_info;
    let style_name = match &style.name {
        Some(name) => format!("name=\"{}\" ", escape_xml(name)),
        None => String::new(),
    };
    let flag = |b: bool| if b { "1" } else { "0" };
    format!(
        "{XML_DECLARATION}\n<table xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" {attributes}>{auto_filter}<tableColumns count=\"{}\">{columns}</tableColumns><tableStyleInfo {style_name}showFirstColumn=\"{}\" showLastColumn=\"{}\" showRowStripes=\"{}\" showColumnStripes=\"{}\"/></table>",
        table.columns.len(),
        flag(style.show_first_column),
        flag(style.show_last_column),
        flag(style.show_row_stripes),
        flag(style.show_column_stripes),
    )
}

/// The range of a table without its totals rows
fn auto_filter_reference(reference: &str, totals_row_count: u32) -> Option<String> {
    let (first, last) = reference.split_once(':')?;
    let (row, column) = cell_position(last)?;
    let row = row - totals_row_count as i32;
    Some(format!("{first}:{}{row}", number_to_column(column)?))
}

/// The `<legacyDrawing>` and `<tableParts>` elements of a worksheet
pub(crate) fn get_parts_sections(worksheet: &Worksheet, parts: &SheetParts) -> (String, String) {
    let legacy_drawing = match (worksheet.comments.is_empty(), parts.legacy_drawing_id()) {
        (false, Some(id)) => format!("<legacyDrawing r:id=\"{id}\"/>"),
        _ => String::new(),
    };
    let ids = parts.table_ids();
    let table_parts = if ids.is_empty() {
        String::new()
    } else {
        let list: String = ids
            .iter()
            .map(|id| format!("<tablePart r:id=\"{id}\"/>"))
            .collect();
        format!("<tableParts count=\"{}\">{list}</tableParts>", ids.len())
    };
    (legacy_drawing, table_parts)
}
