//! Database catalog of table schemas.

use std::collections::HashMap;

use chronicle_common::{ColumnId, Error, IndexId, Result, TableId};

use crate::column::Column;
use crate::index_meta::TableIndex;
use crate::name::{lookup_key, names_eq};
use crate::table::Table;

/// Catalog of tables (schema metadata + heap page lists).
#[derive(Debug, Default, Clone)]
pub struct Catalog {
    next_table_id: u64,
    next_column_id: u64,
    next_index_id: u64,
    /// Lookup from lowercase table name to index in [`Catalog::tables`].
    by_name: HashMap<String, usize>,
    /// Tables in creation order.
    tables: Vec<Table>,
}

impl Catalog {
    /// Creates an empty catalog.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns table names in creation order (case-preserved).
    #[must_use]
    pub fn table_names(&self) -> Vec<String> {
        self.tables.iter().map(|t| t.name.clone()).collect()
    }

    /// Returns true when a table with this name exists.
    #[must_use]
    pub fn has_table(&self, name: &str) -> bool {
        self.by_name.contains_key(&lookup_key(name))
    }

    /// Borrows a table by name.
    #[must_use]
    pub fn table(&self, name: &str) -> Option<&Table> {
        self.by_name
            .get(&lookup_key(name))
            .map(|&idx| &self.tables[idx])
    }

    /// Mutably borrows a table by name.
    pub fn table_mut(&mut self, name: &str) -> Option<&mut Table> {
        let idx = *self.by_name.get(&lookup_key(name))?;
        Some(&mut self.tables[idx])
    }

    /// Returns all tables in creation order.
    #[must_use]
    pub fn tables_slice(&self) -> &[Table] {
        &self.tables
    }

    /// Next table id counter (for persistence).
    #[must_use]
    pub fn next_table_id_value(&self) -> u64 {
        self.next_table_id
    }

    /// Next column id counter (for persistence).
    #[must_use]
    pub fn next_column_id_value(&self) -> u64 {
        self.next_column_id
    }

    /// Next index id counter (for persistence).
    #[must_use]
    pub fn next_index_id_value(&self) -> u64 {
        self.next_index_id
    }

    /// Restores id counters after loading from disk.
    pub fn set_id_counters(&mut self, next_table_id: u64, next_column_id: u64, next_index_id: u64) {
        self.next_table_id = next_table_id;
        self.next_column_id = next_column_id;
        self.next_index_id = next_index_id;
    }

    /// Restores a previously persisted table into the catalog.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Catalog`] on duplicate names.
    pub fn restore_table(&mut self, mut table: Table) -> Result<()> {
        if self.has_table(&table.name) {
            return Err(Error::Catalog(format!(
                "duplicate table `{}` while loading catalog",
                table.name
            )));
        }
        table.primary_key = table.columns.iter().position(|c| c.primary_key);
        let index = self.tables.len();
        self.by_name.insert(lookup_key(&table.name), index);
        self.tables.push(table);
        Ok(())
    }

    /// Creates a new table.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Catalog`] when the table or a column name is duplicated,
    /// when no columns are provided, or when more than one primary key is declared.
    pub fn create_table(
        &mut self,
        name: impl Into<String>,
        columns: Vec<Column>,
    ) -> Result<TableId> {
        let name = name.into();
        if name.is_empty() {
            return Err(Error::Catalog("table name cannot be empty".to_owned()));
        }
        if columns.is_empty() {
            return Err(Error::Catalog(format!(
                "table `{name}` must have at least one column"
            )));
        }
        if self.has_table(&name) {
            return Err(Error::Catalog(format!("table `{name}` already exists")));
        }

        let pk_count = columns.iter().filter(|c| c.primary_key).count();
        if pk_count > 1 {
            return Err(Error::Catalog(format!(
                "table `{name}` may declare at most one PRIMARY KEY column"
            )));
        }

        for (i, column) in columns.iter().enumerate() {
            for other in &columns[..i] {
                if names_eq(&column.name, &other.name) {
                    return Err(Error::Catalog(format!(
                        "duplicate column `{}` in table `{name}`",
                        column.name
                    )));
                }
            }
        }

        let id = TableId(self.next_table_id);
        self.next_table_id = self.next_table_id.saturating_add(1);
        let table = Table::new(id, name.clone(), columns);
        let index = self.tables.len();
        self.by_name.insert(lookup_key(&name), index);
        self.tables.push(table);
        Ok(id)
    }

    /// Allocates the next column identifier.
    pub fn alloc_column_id(&mut self) -> ColumnId {
        let id = ColumnId(self.next_column_id);
        self.next_column_id = self.next_column_id.saturating_add(1);
        id
    }

    /// Allocates the next index identifier.
    pub fn alloc_index_id(&mut self) -> IndexId {
        let id = IndexId(self.next_index_id);
        self.next_index_id = self.next_index_id.saturating_add(1);
        id
    }

    /// Adds an index descriptor to a table.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Catalog`] when the table or index name is invalid.
    pub fn add_index(&mut self, table_name: &str, index: TableIndex) -> Result<()> {
        let table = self
            .table_mut(table_name)
            .ok_or_else(|| Error::Catalog(format!("table `{table_name}` does not exist")))?;
        if table
            .indexes
            .iter()
            .any(|existing| names_eq(&existing.name, &index.name))
        {
            return Err(Error::Catalog(format!(
                "index `{}` already exists on table `{table_name}`",
                index.name
            )));
        }
        if index.column_index >= table.columns.len() {
            return Err(Error::Catalog(format!(
                "index column index {} out of range for table `{table_name}`",
                index.column_index
            )));
        }
        table.indexes.push(index);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chronicle_common::DataType;

    use super::*;
    use crate::column::Column;

    #[test]
    fn create_and_lookup_table() {
        let mut catalog = Catalog::new();
        let col = Column::new(
            catalog.alloc_column_id(),
            "id",
            DataType::Integer,
            true,
            true,
        );
        catalog.create_table("Users", vec![col]).expect("create");
        assert!(catalog.has_table("users"));
        assert_eq!(catalog.table("USERS").unwrap().name, "Users");
    }

    #[test]
    fn rejects_duplicate_table() {
        let mut catalog = Catalog::new();
        let col = Column::new(
            catalog.alloc_column_id(),
            "id",
            DataType::Integer,
            true,
            true,
        );
        catalog
            .create_table("t", vec![col.clone()])
            .expect("create");
        let err = catalog.create_table("T", vec![col]).expect_err("dup");
        assert!(matches!(err, Error::Catalog(_)));
    }
}
