//! CSV reader mirroring Desbordante's `CSVParser` semantics.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use crate::error::{DesbordanteError, Result};

/// Configuration matching C++ `CSVConfig`.
#[derive(Debug, Clone)]
pub struct CsvConfig {
    /// Field separator character (default `','`).
    pub separator: char,
    /// Whether the first line contains column names (default `true`).
    pub has_header: bool,
}

impl Default for CsvConfig {
    fn default() -> Self {
        Self {
            separator: ',',
            has_header: true,
        }
    }
}

/// Parsed CSV dataset ready for relational modeling (`Relation` or `ColumnDomains`).
#[derive(Debug, Clone)]
pub struct CsvData {
    /// Relation name (usually file basename).
    pub name: String,
    /// Column names (header fields or `"0"`, `"1"`, ...).
    pub headers: Vec<String>,
    /// Data rows with length matching `headers.len()`.
    pub rows: Vec<Vec<String>>,
}

/// Reads and parses a CSV file preserving ragged (variable-width) rows for transactional data.
///
/// # Errors
/// Returns [`DesbordanteError::InvalidConfig`] for `'\0'` separators or
/// [`DesbordanteError::Io`] on open/read failure.
pub fn read_ragged_csv_file(path: &Path, config: &CsvConfig) -> Result<CsvData> {
    read_csv_file_impl(path, config, false)
}

/// Reads and parses a CSV file from disk using Desbordante's exact line semantics.
///
/// # Errors
/// Returns [`DesbordanteError::InvalidConfig`] for `'\0'` separators or
/// [`DesbordanteError::Io`] on open/read failure.
pub fn read_csv_file(path: &Path, config: &CsvConfig) -> Result<CsvData> {
    read_csv_file_impl(path, config, true)
}

fn read_csv_file_impl(path: &Path, config: &CsvConfig, filter_len: bool) -> Result<CsvData> {
    if config.separator == '\0' {
        return Err(DesbordanteError::InvalidConfig(
            "Invalid separator '\\0'".to_string(),
        ));
    }
    let file = File::open(path)
        .map_err(|e| DesbordanteError::Io(format!("couldn't find file {}: {e}", path.display())))?;
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "relation".to_string());
    let mut reader = BufReader::new(file);
    let mut buf = String::new();
    let mut lines = Vec::new();
    loop {
        buf.clear();
        let n = reader
            .read_line(&mut buf)
            .map_err(|e| DesbordanteError::Io(format!("error reading {}: {e}", path.display())))?;
        if n == 0 {
            break;
        }
        lines.push(buf.trim_end_matches(['\r', '\n']).to_string());
    }
    parse_csv_lines(&name, lines, config, filter_len)
}

/// Parses CSV text from an in-memory string.
///
/// # Errors
/// Returns [`DesbordanteError::InvalidConfig`] if `separator` is `'\0'`.
pub fn read_csv_str(name: &str, input: &str, config: &CsvConfig) -> Result<CsvData> {
    if config.separator == '\0' {
        return Err(DesbordanteError::InvalidConfig(
            "Invalid separator '\\0'".to_string(),
        ));
    }
    let lines: Vec<String> = input.lines().map(ToOwned::to_owned).collect();
    parse_csv_lines(name, lines, config, true)
}

/// Parses ragged CSV text (variable number of columns per row) from a string.
///
/// # Errors
/// Returns [`DesbordanteError::InvalidConfig`] if `separator` is `'\0'`.
pub fn read_ragged_csv_str(name: &str, input: &str, config: &CsvConfig) -> Result<CsvData> {
    if config.separator == '\0' {
        return Err(DesbordanteError::InvalidConfig(
            "Invalid separator '\\0'".to_string(),
        ));
    }
    let lines: Vec<String> = input.lines().map(ToOwned::to_owned).collect();
    parse_csv_lines(name, lines, config, false)
}

fn parse_csv_lines(
    name: &str,
    lines: Vec<String>,
    config: &CsvConfig,
    filter_len: bool,
) -> Result<CsvData> {
    let Some(first_raw) = lines.first() else {
        return Ok(CsvData {
            name: name.to_string(),
            headers: Vec::new(),
            rows: Vec::new(),
        });
    };
    let first_trimmed = rtrim_ascii_ws(first_raw);
    let first_fields = parse_line(first_trimmed, config.separator);
    let num_cols = first_fields.len();

    let (headers, start_idx) = if config.has_header {
        (first_fields, 1)
    } else {
        ((0..num_cols).map(|i| i.to_string()).collect(), 0)
    };

    let mut rows = Vec::with_capacity(lines.len().saturating_sub(start_idx));
    for raw in &lines[start_idx..] {
        let trimmed = rtrim_ascii_ws(raw);
        let mut parsed = parse_line(trimmed, config.separator);
        if num_cols == 1 && parsed.is_empty() {
            parsed.push(String::new());
        }
        if filter_len && parsed.len() != num_cols {
            continue;
        }
        rows.push(parsed);
    }

    Ok(CsvData {
        name: name.to_string(),
        headers,
        rows,
    })
}

fn rtrim_ascii_ws(s: &str) -> &str {
    s.trim_end_matches([' ', '\t', '\r', '\n', '\x0b', '\x0c'])
}

/// Parses a single CSV line matching Desbordante's `CSVParser::ParseString`.
pub fn parse_line(line: &str, separator: char) -> Vec<String> {
    if line.is_empty() {
        return Vec::new();
    }

    let mut fields = Vec::new();
    let mut chars = line.chars().peekable();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut field_started_quoted = false;
    let mut first_char_in_field = true;

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                current.push(c);
            }
        } else if first_char_in_field && c == '"' {
            in_quotes = true;
            field_started_quoted = true;
        } else if c == separator {
            fields.push(std::mem::take(&mut current));
            first_char_in_field = true;
            field_started_quoted = false;
            continue;
        } else if c == '\\' {
            if let Some(next) = chars.next() {
                current.push(next);
            }
        } else if c == '"' && !field_started_quoted {
            in_quotes = true;
        } else {
            current.push(c);
        }
        first_char_in_field = false;
    }
    fields.push(current);
    fields
}
