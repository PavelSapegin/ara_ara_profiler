//! Multi-table unique column domain representation for Inclusion Dependencies (IND).
//!
//! Mirrors Desbordante's `model::ColumnDomain` with a zero-string-compare
//! global intern pool and CSR inverted index (`value_id -> attr_ids`), skipping
//! columns consisting entirely of empty strings (`""`).

use std::path::Path;

use crate::error::{DesbordanteError, Result};
use crate::io::csv::{read_csv_file, read_csv_str, CsvConfig, CsvData};
use crate::model::bitset::FxMap;

/// Deduplicated domain of a single non-empty column.
#[derive(Debug, Clone)]
pub struct ColumnDomain {
    /// Table index in the input table list.
    pub table_id: usize,
    /// Table name.
    pub table_name: String,
    /// Original column index within the table.
    pub column_id: usize,
    /// Column name.
    pub column_name: String,
    /// Distinct value IDs appearing in this column (sorted, deduplicated).
    pub value_ids: Vec<u32>,
}

/// Multi-table collection of non-empty column domains backed by a shared ID pool.
#[derive(Debug, Clone)]
pub struct ColumnDomains {
    /// Non-empty column domains in table/column order.
    pub domains: Vec<ColumnDomain>,
    /// Total distinct values across all loaded tables.
    pub num_values: usize,
    /// Interned ID of the empty string `""` (treated as NULL by Spider), if present.
    pub empty_value_id: Option<u32>,
}

impl ColumnDomains {
    /// Loads multiple CSV files into a shared domain space.
    ///
    /// # Errors
    /// Returns an error if the slice is empty or any file cannot be read or has zero rows.
    pub fn from_csv_files(paths: &[&Path], config: &CsvConfig) -> Result<Self> {
        if paths.is_empty() {
            return Err(DesbordanteError::EmptyDataset(
                "Got an empty tables collection: IND mining is meaningless.".to_string(),
            ));
        }
        let mut tables = Vec::with_capacity(paths.len());
        for p in paths {
            tables.push(read_csv_file(p, config)?);
        }
        Self::from_csv_datasets(&tables)
    }

    /// Loads multiple in-memory CSV strings into a shared domain space.
    ///
    /// # Errors
    /// Returns an error if the slice is empty or any dataset is empty.
    pub fn from_csv_strs(tables: &[(&str, &str)], config: &CsvConfig) -> Result<Self> {
        if tables.is_empty() {
            return Err(DesbordanteError::EmptyDataset(
                "Got an empty tables collection: IND mining is meaningless.".to_string(),
            ));
        }
        let mut datasets = Vec::with_capacity(tables.len());
        for &(name, text) in tables {
            datasets.push(read_csv_str(name, text, config)?);
        }
        Self::from_csv_datasets(&datasets)
    }

    /// Builds column domains from parsed [`CsvData`] tables.
    ///
    /// # Errors
    /// Returns [`DesbordanteError::EmptyDataset`] if no tables are provided or any table is empty.
    pub fn from_csv_datasets(tables: &[CsvData]) -> Result<Self> {
        if tables.is_empty() {
            return Err(DesbordanteError::EmptyDataset(
                "Got an empty tables collection: IND mining is meaningless.".to_string(),
            ));
        }

        let mut intern: FxMap<String, u32> = FxMap::default();
        let mut next_id: u32 = 0;
        let mut domains = Vec::new();

        for (table_id, table) in tables.iter().enumerate() {
            if table.headers.is_empty() || table.rows.is_empty() {
                return Err(DesbordanteError::EmptyDataset(format!(
                    "Got an empty file ({}): IND mining is meaningless.",
                    table.name
                )));
            }
            let n_cols = table.headers.len();
            let mut col_vals: Vec<Vec<u32>> = (0..n_cols)
                .map(|_| Vec::with_capacity(table.rows.len()))
                .collect();

            for row in &table.rows {
                for (c, cell) in row.iter().enumerate() {
                    let id = match intern.get(cell.as_str()) {
                        Some(&id) => id,
                        None => {
                            let id = next_id;
                            next_id += 1;
                            intern.insert(cell.clone(), id);
                            id
                        }
                    };
                    col_vals[c].push(id);
                }
            }

            let empty_id = intern.get("").copied();
            for (col_id, mut vals) in col_vals.into_iter().enumerate() {
                vals.sort_unstable();
                vals.dedup();
                // Mirror ColumnDomain::IsNULL(): skip columns containing only "" (or nothing).
                let is_all_null = vals.is_empty() || (vals.len() == 1 && Some(vals[0]) == empty_id);
                if is_all_null {
                    continue;
                }
                domains.push(ColumnDomain {
                    table_id,
                    table_name: table.name.clone(),
                    column_id: col_id,
                    column_name: table.headers[col_id].clone(),
                    value_ids: vals,
                });
            }
        }

        let empty_value_id = intern.get("").copied();
        Ok(Self {
            domains,
            num_values: next_id as usize,
            empty_value_id,
        })
    }

    /// Number of non-empty attributes across all loaded tables.
    #[inline]
    pub fn num_attributes(&self) -> usize {
        self.domains.len()
    }
}
