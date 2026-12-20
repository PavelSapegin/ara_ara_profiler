//! Dynamic-width attribute bitset (`ColSet`) and deterministic `FxHash` maps.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{BuildHasher, Hash, Hasher};

/// Fast non-cryptographic hasher (FxHash) for internal `ColSet` lattice tables.
#[derive(Default, Clone, Copy)]
pub struct FxBuildHasher;

impl BuildHasher for FxBuildHasher {
    type Hasher = FxHasher;

    #[inline]
    fn build_hasher(&self) -> FxHasher {
        FxHasher(0)
    }
}

/// Streaming FxHash state.
pub struct FxHasher(u64);

const FX_SEED: u64 = 0x517c_c1b7_2722_0a95;

impl FxHasher {
    #[inline]
    fn add_word(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(FX_SEED);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, rem) = bytes.as_chunks::<8>();
        for chunk in chunks {
            self.add_word(u64::from_ne_bytes(*chunk));
        }
        if !rem.is_empty() {
            let mut buf = [0u8; 8];
            buf[..rem.len()].copy_from_slice(rem);
            self.add_word(u64::from_ne_bytes(buf));
        }
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add_word(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add_word(i as u64);
    }
}

/// Fast deterministic `HashMap` keyed by internal types.
pub type FxMap<K, V> = std::collections::HashMap<K, V, FxBuildHasher>;

/// Fast deterministic `HashSet` keyed by internal types.
pub type FxSet<K> = std::collections::HashSet<K, FxBuildHasher>;

#[derive(Clone, Debug)]
enum Bits {
    Inline(u64),
    Wide(Box<[u64]>),
}

/// Set of column indices over a schema of length `len` with inline `u64` fast path.
#[derive(Clone, Debug)]
pub struct ColSet {
    len: usize,
    bits: Bits,
}

impl ColSet {
    /// Creates an empty column set of width `len`.
    pub fn empty(len: usize) -> Self {
        if len <= 64 {
            Self {
                len,
                bits: Bits::Inline(0),
            }
        } else {
            Self {
                len,
                bits: Bits::Wide(vec![0u64; len.div_ceil(64)].into_boxed_slice()),
            }
        }
    }

    /// Creates a full column set containing `0..len`.
    pub fn full(len: usize) -> Self {
        if len <= 64 {
            let mask = if len == 64 {
                u64::MAX
            } else {
                (1u64 << len) - 1
            };
            Self {
                len,
                bits: Bits::Inline(mask),
            }
        } else {
            let words = len.div_ceil(64);
            let mut v = vec![u64::MAX; words];
            let rem = len % 64;
            if rem != 0 {
                v[words - 1] = (1u64 << rem) - 1;
            }
            Self {
                len,
                bits: Bits::Wide(v.into_boxed_slice()),
            }
        }
    }

    /// Creates a singleton set containing `col`.
    pub fn singleton(len: usize, col: usize) -> Self {
        let mut s = Self::empty(len);
        s.insert(col);
        s
    }

    /// Schema width.
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` if no bits are set.
    #[inline]
    pub fn is_empty(&self) -> bool {
        match &self.bits {
            Bits::Inline(w) => *w == 0,
            Bits::Wide(ws) => ws.iter().all(|&w| w == 0),
        }
    }

    /// Number of set columns.
    #[inline]
    pub fn count(&self) -> usize {
        match &self.bits {
            Bits::Inline(w) => w.count_ones() as usize,
            Bits::Wide(ws) => ws.iter().map(|w| w.count_ones() as usize).sum(),
        }
    }

    /// Returns `true` if `col` is set.
    #[inline]
    pub fn contains(&self, col: usize) -> bool {
        debug_assert!(col < self.len);
        match &self.bits {
            Bits::Inline(w) => (w >> col) & 1 != 0,
            Bits::Wide(ws) => (ws[col / 64] >> (col % 64)) & 1 != 0,
        }
    }

    /// Sets bit `col`.
    #[inline]
    pub fn insert(&mut self, col: usize) {
        debug_assert!(col < self.len);
        match &mut self.bits {
            Bits::Inline(w) => *w |= 1u64 << col,
            Bits::Wide(ws) => ws[col / 64] |= 1u64 << (col % 64),
        }
    }

    /// Clears bit `col`.
    #[inline]
    pub fn remove(&mut self, col: usize) {
        debug_assert!(col < self.len);
        match &mut self.bits {
            Bits::Inline(w) => *w &= !(1u64 << col),
            Bits::Wide(ws) => ws[col / 64] &= !(1u64 << (col % 64)),
        }
    }

    /// Clears all bits.
    #[inline]
    pub fn clear(&mut self) {
        match &mut self.bits {
            Bits::Inline(w) => *w = 0,
            Bits::Wide(ws) => ws.fill(0),
        }
    }

    /// Lowest set column index.
    #[inline]
    pub fn first_one(&self) -> Option<usize> {
        match &self.bits {
            Bits::Inline(w) => (*w != 0).then_some(w.trailing_zeros() as usize),
            Bits::Wide(ws) => ws
                .iter()
                .enumerate()
                .find_map(|(i, &w)| (w != 0).then_some(i * 64 + w.trailing_zeros() as usize)),
        }
    }

    /// First differing bit index between `self` and `other`.
    #[inline]
    pub fn single_diff(&self, other: &Self) -> Option<usize> {
        debug_assert_eq!(self.len, other.len);
        match (&self.bits, &other.bits) {
            (Bits::Inline(a), Bits::Inline(b)) => {
                let d = a ^ b;
                (d != 0).then_some(d.trailing_zeros() as usize)
            }
            (Bits::Wide(a), Bits::Wide(b)) => {
                a.iter()
                    .zip(b.iter())
                    .enumerate()
                    .find_map(|(i, (&x, &y))| {
                        let d = x ^ y;
                        (d != 0).then_some(i * 64 + d.trailing_zeros() as usize)
                    })
            }
            _ => unreachable!("ColSet widths must match"),
        }
    }

    /// In-place intersection (`self &= other`).
    #[inline]
    pub fn intersect_with(&mut self, other: &Self) {
        match (&mut self.bits, &other.bits) {
            (Bits::Inline(a), Bits::Inline(b)) => *a &= *b,
            (Bits::Wide(a), Bits::Wide(b)) => {
                for (x, &y) in a.iter_mut().zip(b.iter()) {
                    *x &= y;
                }
            }
            _ => unreachable!("ColSet widths must match"),
        }
    }

    /// In-place union (`self |= other`).
    #[inline]
    pub fn union_with(&mut self, other: &Self) {
        match (&mut self.bits, &other.bits) {
            (Bits::Inline(a), Bits::Inline(b)) => *a |= *b,
            (Bits::Wide(a), Bits::Wide(b)) => {
                for (x, &y) in a.iter_mut().zip(b.iter()) {
                    *x |= y;
                }
            }
            _ => unreachable!("ColSet widths must match"),
        }
    }

    /// In-place difference (`self &= !other`).
    #[inline]
    pub fn subtract_with(&mut self, other: &Self) {
        match (&mut self.bits, &other.bits) {
            (Bits::Inline(a), Bits::Inline(b)) => *a &= !*b,
            (Bits::Wide(a), Bits::Wide(b)) => {
                for (x, &y) in a.iter_mut().zip(b.iter()) {
                    *x &= !y;
                }
            }
            _ => unreachable!("ColSet widths must match"),
        }
    }

    /// Returns `self & other`.
    #[inline]
    pub fn intersect(&self, other: &Self) -> Self {
        let mut r = self.clone();
        r.intersect_with(other);
        r
    }

    /// Returns `self | other`.
    #[inline]
    pub fn union(&self, other: &Self) -> Self {
        let mut r = self.clone();
        r.union_with(other);
        r
    }

    /// Returns `self & !other`.
    #[inline]
    pub fn difference(&self, other: &Self) -> Self {
        let mut r = self.clone();
        r.subtract_with(other);
        r
    }

    /// Returns `true` if `self` is a subset of `other`.
    #[inline]
    pub fn is_subset_of(&self, other: &Self) -> bool {
        match (&self.bits, &other.bits) {
            (Bits::Inline(a), Bits::Inline(b)) => (*a & !*b) == 0,
            (Bits::Wide(a), Bits::Wide(b)) => a.iter().zip(b.iter()).all(|(&x, &y)| (x & !y) == 0),
            _ => unreachable!("ColSet widths must match"),
        }
    }

    /// Returns `true` if `self` and `other` share at least one column.
    #[inline]
    pub fn intersects(&self, other: &Self) -> bool {
        match (&self.bits, &other.bits) {
            (Bits::Inline(a), Bits::Inline(b)) => (*a & *b) != 0,
            (Bits::Wide(a), Bits::Wide(b)) => a.iter().zip(b.iter()).any(|(&x, &y)| (x & y) != 0),
            _ => unreachable!("ColSet widths must match"),
        }
    }

    /// Checks TANE / Apriori-Gen prefix sharing order.
    pub fn shares_prefix_before(&self, other: &Self) -> bool {
        let mut a = self.iter();
        let mut b = other.iter();
        loop {
            match (a.next(), b.next()) {
                (Some(x), Some(y)) => {
                    if x != y {
                        return a.next().is_none() && b.next().is_none() && x < y;
                    }
                }
                _ => return false,
            }
        }
    }

    /// Iterates over set indices in ascending order.
    #[inline]
    pub fn iter(&self) -> ColSetIter<'_> {
        match &self.bits {
            Bits::Inline(w) => ColSetIter {
                words: None,
                word_idx: 0,
                current: *w,
            },
            Bits::Wide(ws) => ColSetIter {
                words: Some(ws),
                word_idx: 0,
                current: ws.first().copied().unwrap_or(0),
            },
        }
    }

    /// Collects set indices in ascending order.
    pub fn indices(&self) -> Vec<usize> {
        self.iter().collect()
    }
}

/// Ascending iterator over set bits in a [`ColSet`].
pub struct ColSetIter<'a> {
    words: Option<&'a [u64]>,
    word_idx: usize,
    current: u64,
}

impl Iterator for ColSetIter<'_> {
    type Item = usize;

    #[inline]
    fn next(&mut self) -> Option<usize> {
        while self.current == 0 {
            let ws = self.words?;
            self.word_idx += 1;
            self.current = *ws.get(self.word_idx)?;
        }
        let tz = self.current.trailing_zeros() as usize;
        self.current &= self.current - 1;
        Some(self.word_idx * 64 + tz)
    }
}

impl PartialEq for ColSet {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        if self.len != other.len {
            return false;
        }
        match (&self.bits, &other.bits) {
            (Bits::Inline(a), Bits::Inline(b)) => a == b,
            (Bits::Wide(a), Bits::Wide(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for ColSet {}

impl Hash for ColSet {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.len.hash(state);
        match &self.bits {
            Bits::Inline(w) => w.hash(state),
            Bits::Wide(ws) => ws.hash(state),
        }
    }
}

impl Ord for ColSet {
    fn cmp(&self, other: &Self) -> Ordering {
        self.count()
            .cmp(&other.count())
            .then_with(|| self.iter().cmp(other.iter()))
    }
}

impl PartialOrd for ColSet {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for ColSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[")?;
        for (i, col) in self.iter().enumerate() {
            if i > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{col}")?;
        }
        write!(f, "]")
    }
}
