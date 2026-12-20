//! Column-layout relational data model shared by FD and UCC engines.

use std::path::Path;

use crate::error::{DesbordanteError, Result};
use crate::io::csv::{read_csv_file, read_csv_str, CsvConfig, CsvData};
use crate::model::bitset::FxMap;
use crate::model::pli::PositionListIndex;

/// Columnar relation with precomputed single-column stripped partitions (PLIs).
#[derive(Debug, Clone)]
pub struct Relation {
    /// Relation name.
    pub name: String,
    /// Column names in schema order.
    pub column_names: Vec<String>,
    /// Total number of rows.
    pub num_rows: usize,
    /// Single-column PLIs indexed by column index.
    pub column_plis: Vec<PositionListIndex>,
}

impl Relation {
    /// Loads a relation from a CSV file on disk.
    ///
    /// # Errors
    /// Returns an error if reading fails or the relation has zero columns.
    pub fn from_csv_file(path: &Path, config: &CsvConfig) -> Result<Self> {
        let csv = read_csv_file(path, config)?;
        Self::from_csv_data(csv)
    }

    /// Loads a relation from an in-memory CSV string.
    ///
    /// # Errors
    /// Returns an error if parsing fails or the relation has zero columns.
    pub fn from_csv_str(name: &str, input: &str, config: &CsvConfig) -> Result<Self> {
        let csv = read_csv_str(name, input, config)?;
        Self::from_csv_data(csv)
    }

    /// Builds a relation from parsed [`CsvData`] (matching `ToValueIdColumns`).
    ///
    /// # Errors
    /// Returns [`DesbordanteError::EmptyDataset`] if there are zero columns.
    pub fn from_csv_data(csv: CsvData) -> Result<Self> {
        let num_cols = csv.headers.len();
        if num_cols == 0 {
            return Err(DesbordanteError::EmptyDataset(
                "Got an empty dataset: mining is meaningless.".to_string(),
            ));
        }
        let num_rows = csv.rows.len();
        let mut intern: FxMap<String, u32> = FxMap::default();
        let mut next_id: u32 = 0;
        let mut columns: Vec<Vec<u32>> = (0..num_cols)
            .map(|_| Vec::with_capacity(num_rows))
            .collect();

        for row in csv.rows {
            for (col_idx, cell) in row.into_iter().enumerate() {
                let id = *intern.entry(cell).or_insert_with(|| {
                    let v = next_id;
                    next_id += 1;
                    v
                });
                columns[col_idx].push(id);
            }
        }

        let column_plis = columns
            .iter()
            .map(|col| {
                let mut pli = PositionListIndex::from_values(col);
                pli.cache_probing_table();
                pli
            })
            .collect();

        Ok(Self {
            name: csv.name,
            column_names: csv.headers,
            num_rows,
            column_plis,
        })
    }

    /// Number of columns in the schema.
    #[inline]
    pub fn num_columns(&self) -> usize {
        self.column_names.len()
    }

    /// Number of rows in the relation.
    #[inline]
    pub fn num_rows(&self) -> usize {
        self.num_rows
    }

    /// Total number of unordered tuple pairs `n * (n - 1) / 2`.
    #[inline]
    pub fn num_tuple_pairs(&self) -> u64 {
        let n = self.num_rows as u64;
        n.saturating_mul(n.saturating_sub(1)) / 2
    }

    /// Returns the precomputed PLI for column `idx`.
    #[inline]
    pub fn column_pli(&self, idx: usize) -> &PositionListIndex {
        &self.column_plis[idx]
    }
}
