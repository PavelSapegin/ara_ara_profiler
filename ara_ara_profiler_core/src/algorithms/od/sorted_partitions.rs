//! Typed sorted partitions and swap/merge checking for Desbordante's **ORDER** algorithm.

use std::borrow::Cow;
use std::cmp::Ordering;

use crate::io::csv::CsvData;
use crate::model::bitset::{FxMap, FxSet};

/// Relative-difference tolerance count matching upstream `DoubleType::kDefaultEpsCount`.
const DOUBLE_EPS_COUNT: f64 = 5.0;

// Bit positions matching upstream `TypedColumnDataFactory::kAllCandidateTypes`.
const BIT_DATE: u8 = 1 << 0;
const BIT_INT: u8 = 1 << 1;
const BIT_BIGINT: u8 = 1 << 2;
const BIT_DOUBLE: u8 = 1 << 3;
const BIT_BOOL: u8 = 1 << 4;
const BIT_STRING: u8 = 1 << 5;
const ALL_CANDIDATE_BITS: u8 = 0b0011_1111;

const BITS_DATE_DELIM: u8 = BIT_DATE;
const BITS_INT: u8 = BIT_INT | BIT_BIGINT | BIT_DOUBLE;
const BITS_BIGINT: u8 = BIT_BIGINT | BIT_DOUBLE;
const BITS_DOUBLE: u8 = BIT_DOUBLE;
const BITS_BOOL: u8 = BIT_BOOL;
const BITS_STRING: u8 = BIT_STRING;

/// Outcome of comparing two [`SortedPartition`]s with [`check_for_swap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValidityType {
    /// `rhs` refines `lhs` in matching order without swaps or merges.
    Valid,
    /// Order-compatible (no swaps), but at least one `rhs` class spans multiple `lhs` classes.
    Merge,
    /// Order inversion (swap) exists between `lhs` and `rhs`.
    Swap,
}

/// Ordered list of equivalence classes over tuple indices.
///
/// Each inner equivalence class is kept sorted ascending by tuple index so
/// [`check_for_swap`] performs linear two-pointer set differences without hashing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortedPartition {
    eq_classes: Vec<Vec<usize>>,
    num_rows: usize,
}

impl SortedPartition {
    /// Constructs a new [`SortedPartition`] from ordered equivalence classes.
    pub fn new(mut eq_classes: Vec<Vec<usize>>, num_rows: usize) -> Self {
        for class in &mut eq_classes {
            if class.len() > 1 {
                class.sort_unstable();
            }
        }
        Self {
            eq_classes,
            num_rows,
        }
    }

    /// Returns the ordered equivalence classes.
    pub fn eq_classes(&self) -> &[Vec<usize>] {
        &self.eq_classes
    }

    /// Returns the number of equivalence classes.
    pub fn len(&self) -> usize {
        self.eq_classes.len()
    }

    /// Returns `true` if the partition has no equivalence classes.
    pub fn is_empty(&self) -> bool {
        self.eq_classes.is_empty()
    }

    /// Returns the total row count associated with this partition.
    pub fn num_rows(&self) -> usize {
        self.num_rows
    }

    /// Refines `self` by intersecting it with `other`, preserving `self`'s class order
    /// and splitting ties according to `other`'s equivalence class order.
    pub fn intersect(&mut self, other: &Self) {
        if other.eq_classes.len() <= 1 || self.eq_classes.is_empty() {
            return;
        }

        let mut self_pos: FxMap<usize, usize> =
            FxMap::with_capacity_and_hasher(self.num_rows, Default::default());
        for (idx, class) in self.eq_classes.iter().enumerate() {
            if class.len() <= 1 {
                continue;
            }
            for &tuple_idx in class {
                self_pos.insert(tuple_idx, idx);
            }
        }

        let mut hash_product: FxMap<usize, Vec<Vec<usize>>> =
            FxMap::with_capacity_and_hasher(self_pos.len(), Default::default());
        let mut visited: Vec<usize> = Vec::new();
        let mut visited_set: FxSet<usize> = FxSet::default();

        for other_class in &other.eq_classes {
            visited.clear();
            visited_set.clear();
            for &tuple_idx in other_class {
                let Some(&pos) = self_pos.get(&tuple_idx) else {
                    continue;
                };
                if visited_set.insert(pos) {
                    visited.push(pos);
                }
                let groups = hash_product.entry(pos).or_insert_with(|| vec![Vec::new()]);
                if let Some(last) = groups.last_mut() {
                    last.push(tuple_idx);
                }
            }
            for pos in &visited {
                if let Some(groups) = hash_product.get_mut(pos) {
                    groups.push(Vec::new());
                }
            }
        }

        let mut next_classes = Vec::with_capacity(self.num_rows.min(self.eq_classes.len() * 2));
        for (idx, class) in self.eq_classes.iter().enumerate() {
            if class.len() == 1 {
                next_classes.push(class.clone());
            } else if let Some(groups) = hash_product.remove(&idx) {
                for mut group in groups {
                    if !group.is_empty() {
                        if group.len() > 1 {
                            group.sort_unstable();
                        }
                        next_classes.push(group);
                    }
                }
            }
        }
        next_classes.shrink_to_fit();
        self.eq_classes = next_classes;
    }
}

/// Checks whether `lhs` and `rhs` satisfy a valid OD, a merge, or a swap violation.
///
/// Matches upstream `algos::order::CheckForSwap`:
/// - Returns [`ValidityType::Valid`] when `rhs` refines `lhs` in order.
/// - Returns [`ValidityType::Merge`] when no swap occurs, and at least one `rhs`
///   class spans multiple `lhs` classes.
/// - Returns [`ValidityType::Swap`] immediately upon the first order inversion.
pub fn check_for_swap(lhs: &SortedPartition, rhs: &SortedPartition) -> ValidityType {
    let l_classes = lhs.eq_classes();
    let r_classes = rhs.eq_classes();
    let mut res = ValidityType::Valid;
    let mut l_i = 0usize;
    let mut r_i = 0usize;
    let mut next_l = true;
    let mut next_r = true;
    let mut l_eq: Cow<'_, [usize]> = Cow::Borrowed(&[]);
    let mut r_eq: Cow<'_, [usize]> = Cow::Borrowed(&[]);

    while l_i < l_classes.len() && r_i < r_classes.len() {
        if next_l {
            l_eq = Cow::Borrowed(&l_classes[l_i]);
        }
        if next_r {
            r_eq = Cow::Borrowed(&r_classes[r_i]);
        }

        if l_eq.len() < r_eq.len() {
            let Some(remainder) = subset_difference(&l_eq, &r_eq) else {
                return ValidityType::Swap;
            };
            r_eq = Cow::Owned(remainder);
            res = ValidityType::Merge;
            l_i += 1;
            next_l = true;
            next_r = false;
        } else {
            let Some(remainder) = subset_difference(&r_eq, &l_eq) else {
                return ValidityType::Swap;
            };
            r_i += 1;
            next_r = true;
            if remainder.is_empty() {
                l_i += 1;
                next_l = true;
            } else {
                l_eq = Cow::Owned(remainder);
                next_l = false;
            }
        }
    }

    res
}

/// Checks if sorted slice `small` is a subset of sorted slice `large`.
///
/// Returns `Some(large \ small)` in ascending order if true, or `None` otherwise.
fn subset_difference(small: &[usize], large: &[usize]) -> Option<Vec<usize>> {
    let mut i = 0usize;
    let mut j = 0usize;
    let mut remainder = Vec::with_capacity(large.len().saturating_sub(small.len()));

    while i < small.len() && j < large.len() {
        match small[i].cmp(&large[j]) {
            Ordering::Equal => {
                i += 1;
                j += 1;
            }
            Ordering::Greater => {
                remainder.push(large[j]);
                j += 1;
            }
            Ordering::Less => return None,
        }
    }

    if i < small.len() {
        return None;
    }
    remainder.extend_from_slice(&large[j..]);
    Some(remainder)
}

/// Column type deduced using upstream `TypedColumnDataFactory::DeduceColumnType` rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColumnType {
    Date,
    Int,
    BigInt,
    Double,
    Bool,
    String,
    Undefined,
    Mixed,
}

impl ColumnType {
    fn is_ordered(self) -> bool {
        !matches!(self, Self::Undefined | Self::Mixed)
    }
}

/// Built single-column partitions for all ordered columns plus retained non-null row count.
pub(crate) struct SingleColumnPartitions {
    pub(crate) partitions: Vec<(usize, SortedPartition)>,
    pub(crate) non_null_rows: usize,
}

/// Deduces column types, drops rows containing `""` or `"NULL"` in any ordered column,
/// and builds typed [`SortedPartition`]s matching upstream `ORDER`.
pub(crate) fn build_single_column_partitions(data: &CsvData) -> SingleColumnPartitions {
    let num_cols = data.headers.len();
    if num_cols == 0 || data.rows.is_empty() {
        return SingleColumnPartitions {
            partitions: Vec::new(),
            non_null_rows: 0,
        };
    }

    // Match upstream `ColumnLayoutTypedRelationData::CreateFrom`: skip ragged rows.
    let mut columns: Vec<Vec<&str>> = (0..num_cols).map(|_| Vec::new()).collect();
    let mut num_rows = 0usize;
    for row in &data.rows {
        if row.len() != num_cols {
            continue;
        }
        for (col_idx, cell) in row.iter().enumerate() {
            columns[col_idx].push(cell.as_str());
        }
        num_rows += 1;
    }

    if num_rows == 0 {
        return SingleColumnPartitions {
            partitions: Vec::new(),
            non_null_rows: 0,
        };
    }

    let col_types: Vec<ColumnType> = columns.iter().map(|col| deduce_column_type(col)).collect();

    // Match upstream `GetNullIndices`: union of null/empty rows across all ordered columns.
    let mut is_null_row = vec![false; num_rows];
    for (col_idx, col) in columns.iter().enumerate() {
        if !col_types[col_idx].is_ordered() {
            continue;
        }
        for (row_idx, &val) in col.iter().enumerate() {
            if is_null_or_empty(val) {
                is_null_row[row_idx] = true;
            }
        }
    }

    let valid_rows: Vec<usize> = is_null_row
        .iter()
        .enumerate()
        .filter_map(|(idx, &dropped)| (!dropped).then_some(idx))
        .collect();
    let non_null_rows = valid_rows.len();

    if non_null_rows == 0 {
        return SingleColumnPartitions {
            partitions: Vec::new(),
            non_null_rows: 0,
        };
    }

    let mut partitions = Vec::new();
    for (col_idx, col) in columns.iter().enumerate() {
        let col_type = col_types[col_idx];
        if !col_type.is_ordered() {
            continue;
        }
        let eq_classes = build_sorted_eq_classes(col, col_type, &valid_rows);
        partitions.push((col_idx, SortedPartition::new(eq_classes, num_rows)));
    }

    SingleColumnPartitions {
        partitions,
        non_null_rows,
    }
}

fn build_sorted_eq_classes(
    col: &[&str],
    col_type: ColumnType,
    valid_rows: &[usize],
) -> Vec<Vec<usize>> {
    match col_type {
        ColumnType::Date => {
            let mut entries: Vec<(usize, u32)> = valid_rows
                .iter()
                .map(|&r| (r, parse_date(col[r]).map_or(0, |(d, _)| d)))
                .collect();
            entries.sort_unstable_by_key(|&(_, v)| v);
            group_sorted_eq(&entries, |a, b| a == b)
        }
        ColumnType::Int => {
            // Upstream regex `^[+-]?\d{1,19}$` can match integers beyond `i64::MAX`.
            // Fall back to BigInt (lexicographical string order) instead of panicking.
            let mut parsed = Vec::with_capacity(valid_rows.len());
            let mut all_fit = true;
            for &r in valid_rows {
                match col[r].parse::<i64>() {
                    Ok(v) => parsed.push((r, v)),
                    Err(_) => {
                        all_fit = false;
                        break;
                    }
                }
            }
            if all_fit {
                parsed.sort_unstable_by_key(|&(_, v)| v);
                group_sorted_eq(&parsed, |a, b| a == b)
            } else {
                build_string_eq_classes(col, valid_rows)
            }
        }
        // Upstream `BigIntType` inherits from `StringType` and compares lexicographically.
        ColumnType::BigInt | ColumnType::String => build_string_eq_classes(col, valid_rows),
        ColumnType::Double => {
            let mut entries: Vec<(usize, f64)> = valid_rows
                .iter()
                .map(|&r| {
                    let v = parse_double(col[r]).unwrap_or(f64::NAN);
                    let normalized = if v == 0.0 { 0.0 } else { v };
                    (r, normalized)
                })
                .collect();
            entries.sort_unstable_by(|&(_, a), &(_, b)| a.total_cmp(&b));
            group_sorted_eq(&entries, doubles_approx_equal)
        }
        ColumnType::Bool => {
            let mut entries: Vec<(usize, bool)> = valid_rows
                .iter()
                .map(|&r| (r, parse_bool(col[r]).is_some_and(|(b, _, _)| b)))
                .collect();
            entries.sort_unstable_by_key(|&(_, v)| v);
            group_sorted_eq(&entries, |a, b| a == b)
        }
        ColumnType::Undefined | ColumnType::Mixed => Vec::new(),
    }
}

fn build_string_eq_classes(col: &[&str], valid_rows: &[usize]) -> Vec<Vec<usize>> {
    let mut entries: Vec<(usize, &str)> = valid_rows.iter().map(|&r| (r, col[r])).collect();
    entries.sort_unstable_by_key(|&(_, a)| a);
    group_sorted_eq(&entries, |a, b| a == b)
}

fn group_sorted_eq<T: Copy, F>(entries: &[(usize, T)], eq: F) -> Vec<Vec<usize>>
where
    F: Fn(T, T) -> bool,
{
    let Some(&(first_row, mut prev_val)) = entries.first() else {
        return Vec::new();
    };
    let mut classes = vec![vec![first_row]];
    for &(row, val) in &entries[1..] {
        if eq(prev_val, val) {
            if let Some(last) = classes.last_mut() {
                last.push(row);
            }
        } else {
            classes.push(vec![row]);
        }
        prev_val = val;
    }
    classes
}

/// Relative-difference comparison mirroring upstream `DoubleType::CompareEPS(_, _, 5)`.
///
/// Sorting beforehand uses `f64::total_cmp` (with `-0.0` normalized to `0.0`) so ordering
/// is deterministic and satisfies strict weak ordering even in the presence of `NaN`.
fn doubles_approx_equal(a: f64, b: f64) -> bool {
    if a.is_nan() && b.is_nan() {
        return true;
    }
    if a.is_nan() || b.is_nan() {
        return false;
    }
    if a == b {
        return true;
    }
    if !a.is_finite() || !b.is_finite() {
        return false;
    }
    if (a > 0.0) != (b > 0.0) || a == 0.0 || b == 0.0 {
        return false;
    }
    let rel = (a - b).abs() / a.abs().min(b.abs());
    rel < DOUBLE_EPS_COUNT * f64::EPSILON
}

fn is_null_or_empty(val: &str) -> bool {
    val.is_empty() || val == "NULL"
}

fn deduce_column_type(col: &[&str]) -> ColumnType {
    let mut is_undefined = true;
    let mut candidate_bits = ALL_CANDIDATE_BITS;
    let mut first_type = ColumnType::Undefined;
    let mut disambiguated = false;

    for &val in col {
        if is_null_or_empty(val) {
            continue;
        }
        is_undefined = false;

        if first_type != ColumnType::Undefined && matches_type(first_type, val) {
            if !disambiguated {
                let disambig_bits = match first_type {
                    ColumnType::Date if matches!(parse_date(val), Some((_, true))) => {
                        Some(BITS_DATE_DELIM)
                    }
                    ColumnType::Bool if !matches!(parse_bool(val), Some((_, _, true))) => {
                        Some(BITS_BOOL)
                    }
                    ColumnType::Int if !is_integer_bool(val) => Some(BITS_INT),
                    _ => None,
                };
                if let Some(bits) = disambig_bits {
                    candidate_bits &= bits;
                    disambiguated = true;
                }
            }
            continue;
        }

        let mut matched_type = None;
        let mut new_bits = 0u8;

        for candidate in [
            ColumnType::String,
            ColumnType::Date,
            ColumnType::Int,
            ColumnType::BigInt,
            ColumnType::Double,
            ColumnType::Bool,
        ] {
            if candidate != first_type && matches_type(candidate, val) {
                if first_type == ColumnType::Undefined {
                    first_type = candidate;
                }
                matched_type = Some(candidate);
                new_bits = base_bits(candidate);
                match candidate {
                    ColumnType::Date if matches!(parse_date(val), Some((_, false))) => {
                        new_bits |= BITS_INT;
                    }
                    ColumnType::Int if is_integer_bool(val) => {
                        new_bits |= BITS_BOOL;
                    }
                    ColumnType::Bool if matches!(parse_bool(val), Some((_, _, true))) => {
                        new_bits |= BITS_STRING;
                    }
                    _ => {}
                }
                break;
            }
        }

        if matched_type.is_none() {
            if first_type == ColumnType::Undefined {
                first_type = ColumnType::String;
            }
            new_bits = BITS_STRING;
        }

        candidate_bits &= new_bits;
        if candidate_bits == 0 {
            return ColumnType::Mixed;
        }
    }

    if is_undefined {
        return ColumnType::Undefined;
    }

    if candidate_bits & BIT_DATE != 0 {
        ColumnType::Date
    } else if candidate_bits & BIT_INT != 0 {
        ColumnType::Int
    } else if candidate_bits & BIT_BIGINT != 0 {
        ColumnType::BigInt
    } else if candidate_bits & BIT_DOUBLE != 0 {
        ColumnType::Double
    } else if candidate_bits & BIT_BOOL != 0 {
        ColumnType::Bool
    } else if candidate_bits & BIT_STRING != 0 {
        ColumnType::String
    } else {
        ColumnType::Mixed
    }
}

fn base_bits(col_type: ColumnType) -> u8 {
    match col_type {
        ColumnType::Date => BITS_DATE_DELIM,
        ColumnType::Int => BITS_INT,
        ColumnType::BigInt => BITS_BIGINT,
        ColumnType::Double => BITS_DOUBLE,
        ColumnType::Bool => BITS_BOOL,
        ColumnType::String => BITS_STRING,
        ColumnType::Undefined | ColumnType::Mixed => 0,
    }
}

fn matches_type(col_type: ColumnType, val: &str) -> bool {
    match col_type {
        ColumnType::String => is_string_only(val),
        ColumnType::Date => parse_date(val).is_some(),
        ColumnType::Int => is_int(val),
        ColumnType::BigInt => is_bigint(val),
        ColumnType::Double => parse_double(val).is_some(),
        ColumnType::Bool => parse_bool(val).is_some(),
        ColumnType::Undefined | ColumnType::Mixed => false,
    }
}

/// Mirrors upstream regex `^(.*[^\d\sa-filnprstux.\-\/+].*)$` (case-insensitive).
fn is_string_only(val: &str) -> bool {
    val.chars().any(|c| {
        let lower = c.to_ascii_lowercase();
        !(c.is_ascii_digit()
            || c.is_ascii_whitespace()
            || matches!(
                lower,
                'a'..='f' | 'i' | 'l' | 'n' | 'p' | 'r' | 's' | 't' | 'u' | 'x'
            )
            || matches!(c, '.' | '-' | '\\' | '/' | '+'))
    })
}

fn is_int(val: &str) -> bool {
    let digits = val
        .strip_prefix('+')
        .or_else(|| val.strip_prefix('-'))
        .unwrap_or(val);
    (1..=19).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
}

fn is_bigint(val: &str) -> bool {
    let digits = val
        .strip_prefix('+')
        .or_else(|| val.strip_prefix('-'))
        .unwrap_or(val);
    digits.len() >= 20 && digits.bytes().all(|b| b.is_ascii_digit())
}

fn is_integer_bool(val: &str) -> bool {
    matches!(val.trim(), "0" | "1")
}

/// Returns `Some((value, is_integer_bool, is_string_bool))` if `val` matches upstream bool regex.
fn parse_bool(val: &str) -> Option<(bool, bool, bool)> {
    let trimmed = val.trim();
    if trimmed.eq_ignore_ascii_case("true") {
        Some((true, false, false))
    } else if trimmed.eq_ignore_ascii_case("false") {
        Some((false, false, false))
    } else if trimmed.eq_ignore_ascii_case("t") {
        Some((true, false, true))
    } else if trimmed.eq_ignore_ascii_case("f") {
        Some((false, false, true))
    } else if trimmed == "1" {
        Some((true, true, false))
    } else if trimmed == "0" {
        Some((false, true, false))
    } else {
        None
    }
}

/// Returns `Some((yyyymmdd, is_delimited))` for valid Gregorian dates in `1400..=9999`.
fn parse_date(val: &str) -> Option<(u32, bool)> {
    let bytes = val.as_bytes();
    if bytes.len() < 8 || !bytes[..4].iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: u32 = val[..4].parse().ok()?;
    if !(1400..=9999).contains(&year) {
        return None;
    }

    let (month, day, is_delimited) = if matches!(bytes[4], b'-' | b'.' | b'/') {
        let sep = bytes[4] as char;
        let rest = &val[5..];
        let (m_str, d_str) = rest.split_once(sep)?;
        if !(1..=2).contains(&m_str.len())
            || !(1..=2).contains(&d_str.len())
            || !m_str.bytes().all(|b| b.is_ascii_digit())
            || !d_str.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        (m_str.parse::<u32>().ok()?, d_str.parse::<u32>().ok()?, true)
    } else if bytes.len() == 8 && bytes[4..].iter().all(|b| b.is_ascii_digit()) {
        (
            val[4..6].parse::<u32>().ok()?,
            val[6..8].parse::<u32>().ok()?,
            false,
        )
    } else {
        return None;
    };

    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some((year * 10_000 + month * 100 + day, is_delimited))
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400) => {
            29
        }
        2 => 28,
        _ => 0,
    }
}

/// Parses decimal, scientific, `inf`/`nan`, and hex float literals matching upstream regex.
fn parse_double(val: &str) -> Option<f64> {
    if val.is_empty() {
        return None;
    }
    let (negative, rest) = if let Some(s) = val.strip_prefix('-') {
        (true, s)
    } else if let Some(s) = val.strip_prefix('+') {
        (false, s)
    } else {
        (false, val)
    };

    if rest.eq_ignore_ascii_case("inf") {
        return Some(if negative {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        });
    }
    if rest.eq_ignore_ascii_case("nan") {
        return Some(f64::NAN);
    }
    if let Some(hex_rest) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        let magnitude = parse_hex_float(hex_rest)?;
        return Some(if negative { -magnitude } else { magnitude });
    }

    // Reject underscores/whitespace/special strings Rust's `f64::parse` might accept.
    if !is_decimal_float(rest) {
        return None;
    }
    val.parse::<f64>().ok()
}

fn is_decimal_float(s: &str) -> bool {
    let (mantissa, exp_opt) = match s.find(['e', 'E']) {
        Some(idx) => (&s[..idx], Some(&s[idx + 1..])),
        None => (s, None),
    };

    let valid_mantissa = match mantissa.split_once('.') {
        Some((int_part, frac_part)) => {
            (!int_part.is_empty() || !frac_part.is_empty())
                && int_part.bytes().all(|b| b.is_ascii_digit())
                && frac_part.bytes().all(|b| b.is_ascii_digit())
        }
        None => !mantissa.is_empty() && mantissa.bytes().all(|b| b.is_ascii_digit()),
    };
    if !valid_mantissa {
        return false;
    }

    match exp_opt {
        Some(exp) => {
            let digits = exp
                .strip_prefix('+')
                .or_else(|| exp.strip_prefix('-'))
                .unwrap_or(exp);
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
        }
        None => true,
    }
}

fn parse_hex_float(s: &str) -> Option<f64> {
    let exp_pos = s.find(['p', 'P'])?;
    let mantissa = &s[..exp_pos];
    let exp_str = &s[exp_pos + 1..];
    let exp_digits = exp_str
        .strip_prefix('+')
        .or_else(|| exp_str.strip_prefix('-'))
        .unwrap_or(exp_str);
    if exp_digits.is_empty() || !exp_digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let exp: i32 = exp_str.parse().ok()?;

    let (int_part, frac_part) = match mantissa.split_once('.') {
        Some(pair) => pair,
        None => (mantissa, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    if !int_part.bytes().all(|b| b.is_ascii_hexdigit())
        || !frac_part.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }

    let mut value = 0.0f64;
    for b in int_part.bytes() {
        value = value * 16.0 + f64::from(hex_digit(b)?);
    }
    let mut frac_scale = 1.0f64 / 16.0;
    for b in frac_part.bytes() {
        value += f64::from(hex_digit(b)?) * frac_scale;
        frac_scale /= 16.0;
    }

    if value == 0.0 {
        return Some(0.0);
    }
    if exp > 2200 {
        return Some(f64::INFINITY);
    }
    if exp < -2200 {
        return Some(0.0);
    }
    // Scale by 2^exp in chunks so large exponents never overflow intermediate powers.
    let mut rem = exp;
    while rem > 0 {
        let step = rem.min(1022);
        value *= (2.0f64).powi(step);
        rem -= step;
    }
    while rem < 0 {
        let step = rem.max(-1022);
        value *= (2.0f64).powi(step);
        rem -= step;
    }
    Some(value)
}

fn hex_digit(b: u8) -> Option<u32> {
    (b as char).to_digit(16)
}
