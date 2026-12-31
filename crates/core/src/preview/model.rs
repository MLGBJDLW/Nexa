use serde::Serialize;

pub const WORKBOOK_MAX_SHEETS: usize = 20;
pub const WORKBOOK_MAX_ROWS: usize = 500;
pub const WORKBOOK_MAX_COLUMNS: usize = 60;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewCapabilities {
    pub can_render_structured: bool,
    pub can_extract_text: bool,
    pub needs_external_runtime: bool,
    pub structured_unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum StructuredPreview {
    Document {
        blocks: Vec<PreviewBlock>,
        assets: Vec<PreviewAsset>,
    },
    Workbook {
        sheets: Vec<PreviewSheet>,
        limits: WorkbookPreviewLimits,
        truncated: bool,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PreviewBlock {
    Heading {
        #[serde(skip_serializing_if = "Option::is_none")]
        source_paragraph: Option<u32>,
        level: u8,
        #[serde(skip_serializing_if = "Option::is_none")]
        format: Option<PreviewParagraphFormat>,
        runs: Vec<PreviewRun>,
        alignment: Option<String>,
    },
    Paragraph {
        #[serde(flatten)]
        extracted_lines: Option<crate::evidence::ExtractedLineRange>,
        #[serde(skip_serializing_if = "Option::is_none")]
        source_paragraph: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        format: Option<PreviewParagraphFormat>,
        runs: Vec<PreviewRun>,
        alignment: Option<String>,
    },
    List {
        ordered: bool,
        level: u8,
        items: Vec<PreviewListItem>,
    },
    Table {
        #[serde(skip_serializing_if = "Option::is_none")]
        source_table: Option<u32>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        columns: Vec<u32>,
        rows: Vec<PreviewTableRow>,
    },
    Image {
        asset_id: String,
        alt: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        alignment: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        source_paragraph: Option<u32>,
    },
    // Section properties follow the content they describe. Store each
    // referenced header/footer once, even on documents with many pages.
    WordSection {
        parts: std::collections::BTreeMap<String, String>,
        title_page: bool,
        even_odd: bool,
        continuous: bool,
        width: Option<u32>,
        height: Option<u32>,
        margins: Option<[u32; 4]>,
    },
    WordPart {
        id: String,
        part: String,
        blocks: Vec<PreviewBlock>,
    },
    Slide {
        number: u32,
        slide_count: u32,
        text: String,
        notes: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        layout: Option<Box<super::pptx::SlideLayout>>,
    },
    PageBreak,
    Unsupported {
        message: String,
    },
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewRun {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub color: Option<String>,
    pub background_color: Option<String>,
    pub font_size: Option<String>,
    pub hyperlink: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_points: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertical_align: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub strike: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline_image: Option<Box<PreviewInlineImage>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_field: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewInlineImage {
    pub asset_id: String,
    pub alt: Option<String>,
    pub width: Option<u32>,
}

/// Distances are in Word's native twentieths of a point (twips).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewParagraphFormat {
    pub before: Option<u32>,
    pub after: Option<u32>,
    pub left: Option<i32>,
    pub right: Option<i32>,
    pub first_line: Option<i32>,
    pub line: Option<u32>,
    pub line_rule: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewListItem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_paragraph: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<PreviewParagraphFormat>,
    pub runs: Vec<PreviewRun>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewTableRow {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_row: Option<u32>,
    pub header: bool,
    pub cells: Vec<PreviewTableCell>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewTableCell {
    pub blocks: Vec<PreviewBlock>,
    pub col_span: u32,
    pub row_span: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertical_align: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewAsset {
    pub id: String,
    pub kind: String,
    pub mime_type: String,
    pub path: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbookPreviewLimits {
    pub max_sheets: usize,
    pub max_rows: usize,
    pub max_columns: usize,
}

impl Default for WorkbookPreviewLimits {
    fn default() -> Self {
        Self {
            max_sheets: WORKBOOK_MAX_SHEETS,
            max_rows: WORKBOOK_MAX_ROWS,
            max_columns: WORKBOOK_MAX_COLUMNS,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewSheet {
    pub name: String,
    pub index: usize,
    pub start_row: u32,
    pub start_column: u32,
    pub origin_row: u32,
    pub origin_column: u32,
    pub loaded: bool,
    pub hidden: bool,
    pub row_count: usize,
    pub column_count: usize,
    pub preview_row_count: usize,
    pub preview_column_count: usize,
    pub cells: Vec<PreviewCell>,
    pub merged_ranges: Vec<PreviewMergedRange>,
    pub column_widths: std::collections::BTreeMap<u32, f32>,
    pub row_heights: std::collections::BTreeMap<u32, f32>,
    pub styles: std::collections::BTreeMap<u32, PreviewCellStyle>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewCell {
    pub row: u32,
    pub column: u32,
    pub value: String,
    pub data_type: String,
    pub formula: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewCellStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub wrap: bool,
    pub font_size: Option<f32>,
    pub color: Option<String>,
    pub background: Option<String>,
    pub horizontal: Option<String>,
    pub vertical: Option<String>,
    pub number_format: Option<String>,
    /// Top, right, bottom and left edge bits.
    pub borders: u8,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewMergedRange {
    pub start_row: u32,
    pub start_column: u32,
    pub end_row: u32,
    pub end_column: u32,
}
