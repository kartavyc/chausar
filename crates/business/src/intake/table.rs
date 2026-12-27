//! The table `documents.table` reads out of a file, as this module receives it. The files module
//! owns the reading; this is only its shape.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Cell {
    pub v: String,
    /// `number`, `date`, `bool` or `error` when a workbook said so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub formula: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Row {
    pub n: usize,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SheetInfo {
    pub name: String,
    pub rows: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Table {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub file_id: Option<String>,
    pub sha256: String,
    pub format: String,
    #[serde(default)]
    pub sheets: Vec<SheetInfo>,
    #[serde(default)]
    pub sheet: Option<String>,
    pub header_row: usize,
    pub columns: Vec<String>,
    pub rows: usize,
    #[serde(default)]
    pub above: Vec<String>,
    #[serde(default)]
    pub below: Vec<String>,
    #[serde(default)]
    pub between: Vec<String>,
    #[serde(default)]
    pub sample: Vec<Row>,
    #[serde(default)]
    pub all: Option<Vec<Row>>,
}
