//! Table schema metadata and heap page list.

use std::fmt::Write;

use chronicle_common::{PageId, TableId};

use crate::column::Column;
use crate::index_meta::TableIndex;
use crate::name::names_eq;

/// A row is an ordered list of values matching the table's column list.
pub type Row = Vec<chronicle_common::Value>;

/// Table schema plus the list of heap pages that store its rows.
#[derive(Debug, Clone)]
pub struct Table {
    /// Stable table identifier.
    pub id: TableId,
    /// Case-preserved table name.
    pub name: String,
    /// Columns in definition order.
    pub columns: Vec<Column>,
    /// Heap pages that hold this table's tuples (creation order).
    pub heap_pages: Vec<PageId>,
    /// Indexes defined on this table.
    pub indexes: Vec<TableIndex>,
    /// Index of the primary-key column, if any.
    pub primary_key: Option<usize>,
}

impl Table {
    /// Creates an empty table with the given schema.
    #[must_use]
    pub fn new(id: TableId, name: impl Into<String>, columns: Vec<Column>) -> Self {
        let primary_key = columns.iter().position(|c| c.primary_key);
        Self {
            id,
            name: name.into(),
            columns,
            heap_pages: Vec::new(),
            indexes: Vec::new(),
            primary_key,
        }
    }

    /// Returns the column index for `name` using case-insensitive matching.
    #[must_use]
    pub fn column_index(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| names_eq(&c.name, name))
    }

    /// Returns a column by name.
    #[must_use]
    pub fn column(&self, name: &str) -> Option<&Column> {
        self.column_index(name).map(|i| &self.columns[i])
    }

    /// Formats a human-readable schema description.
    #[must_use]
    pub fn schema_display(&self) -> String {
        let mut out = format!("Table {}\n", self.name);
        for column in &self.columns {
            let mut flags = Vec::new();
            if column.primary_key {
                flags.push("PRIMARY KEY");
            }
            if column.not_null {
                flags.push("NOT NULL");
            }
            let flag_text = if flags.is_empty() {
                String::new()
            } else {
                format!(" {}", flags.join(" "))
            };
            let _ = writeln!(out, "  {} {}{}", column.name, column.data_type, flag_text);
        }
        for index in &self.indexes {
            let col = self
                .columns
                .get(index.column_index)
                .map_or("?", |c| c.name.as_str());
            let uniq = if index.unique { " UNIQUE" } else { "" };
            let _ = writeln!(out, "  INDEX {}{} ({})", index.name, uniq, col);
        }
        out
    }
}
