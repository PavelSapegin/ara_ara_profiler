//! Input/output adapters for tabular data streams.

pub mod csv;

pub use csv::{parse_line, read_csv_file, read_csv_str, CsvConfig, CsvData};
