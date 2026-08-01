//! In-memory heap table storage.

use std::fmt::Write;

use chronicle_common::{Error, Result, TableId, Value};

use crate::column::Column;
use crate::name::names_eq;

/// A row is an ordered list of values matching the table's column list.
pub type Row = Vec<Value>;

/// In-memory table: schema metadata plus heap-stored rows.
#[derive(Debug, Clone)]
pub struct Table {
    /// Stable table identifier.
    pub id: TableId,
    /// Case-preserved table name.
    pub name: String,
    /// Columns in definition order.
    pub columns: Vec<Column>,
    /// Heap rows.
    pub rows: Vec<Row>,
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
            rows: Vec::new(),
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

    /// Number of rows currently stored.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Inserts a fully validated row.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Constraint`] when a primary-key value is duplicated.
    pub fn insert_row(&mut self, row: Row) -> Result<()> {
        if row.len() != self.columns.len() {
            return Err(Error::Internal(format!(
                "row has {} values but table `{}` has {} columns",
                row.len(),
                self.name,
                self.columns.len()
            )));
        }

        if let Some(pk) = self.primary_key {
            let key = &row[pk];
            if !key.is_null() {
                for existing in &self.rows {
                    // Primary-key equality uses value equality; NULL PK is already rejected.
                    if &existing[pk] == key {
                        return Err(Error::Constraint(format!(
                            "duplicate primary key value {key} in table `{}`",
                            self.name
                        )));
                    }
                }
            }
        }

        self.rows.push(row);
        Ok(())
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
        out
    }
}
