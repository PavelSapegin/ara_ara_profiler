//! Functional Dependency (FD / AFD) discovery algorithms.

pub mod afd_metrics;
pub mod depminer;
pub mod fastfds;
pub mod fd_mine;
pub mod fdep;
pub mod fun;
pub mod hyfd;
pub mod hyfd_tree;
pub mod tane;

use std::fmt;
use std::fmt::Write;

use crate::model::bitset::ColSet;

pub use depminer::DepMinerEngine;
pub use fastfds::FastFdsEngine;
pub use fd_mine::FdMineEngine;
pub use fdep::FdepEngine;
pub use fun::{FunConfig, FunEngine};
pub use hyfd::{HyFdConfig, HyFdEngine};
pub use tane::{TaneConfig, TaneEngine};

/// Approximate FD error measures supported by Desbordante's TANE engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AfdErrorMeasure {
    /// Pairwise violation ratio `g1` (Desbordante's `num_tuple_pairs` denominator).
    G1,
    /// Probabilistic dependency complement `1 - pdep(X, A)`.
    Pdep,
    /// Goodman-Kruskal tau complement `1 - tau(X, A)`.
    Tau,
    /// Adjusted probabilistic dependency complement `1 - mu+(X, A)`.
    MuPlus,
    /// Domain-ratio complement `1 - |dom(X)| / |dom(XA)|`.
    Rho,
    /// Normalized mutual information complement `1 - FI(X, A)`.
    Fi,
    /// Fraction of tuples participating in a violating pair.
    G2,
    /// Minimum tuple deletions complement `1 - g3(X, A)`.
    G3,
}

impl AfdErrorMeasure {
    /// Parses a lowercase measure name.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "g1" => Some(Self::G1),
            "g2" => Some(Self::G2),
            "g3" => Some(Self::G3),
            "rho" => Some(Self::Rho),
            "fi" => Some(Self::Fi),
            "tau" => Some(Self::Tau),
            "pdep" => Some(Self::Pdep),
            "mu_plus" => Some(Self::MuPlus),
            _ => None,
        }
    }

    /// Canonical lowercase identifier.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::G1 => "g1",
            Self::G2 => "g2",
            Self::G3 => "g3",
            Self::Rho => "rho",
            Self::Fi => "fi",
            Self::Tau => "tau",
            Self::Pdep => "pdep",
            Self::MuPlus => "mu_plus",
        }
    }
}

/// Exact functional dependency `LHS -> rhs`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fd {
    /// Left-hand side attribute indices.
    pub lhs: ColSet,
    /// Right-hand side attribute index.
    pub rhs: usize,
}

impl Fd {
    /// Constructs a new exact functional dependency.
    pub fn new(lhs: ColSet, rhs: usize) -> Self {
        Self { lhs, rhs }
    }

    /// Formats using Desbordante's exact `FD::ToJSONString` format.
    pub fn to_desbordante_json(&self) -> String {
        let mut s = String::with_capacity(24);
        s.push_str("{\"lhs\": [");
        for (i, idx) in self.lhs.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let _ = write!(s, "{idx}");
        }
        s.push_str("], \"rhs\": ");
        let _ = write!(s, "{}}}", self.rhs);
        s
    }
}

impl fmt::Display for Fd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} -> {}", self.lhs, self.rhs)
    }
}

/// Approximate functional dependency `LHS -> rhs` with its error score.
#[derive(Debug, Clone, PartialEq)]
pub struct Afd {
    /// Left-hand side attribute indices.
    pub lhs: ColSet,
    /// Right-hand side attribute index.
    pub rhs: usize,
    /// Error score (`0.0` = exact FD).
    pub error: f64,
}

impl Afd {
    /// Constructs a new approximate functional dependency.
    pub fn new(lhs: ColSet, rhs: usize, error: f64) -> Self {
        Self { lhs, rhs, error }
    }

    /// Converts into an [`Fd`] discarding the error score.
    pub fn as_fd(&self) -> Fd {
        Fd::new(self.lhs.clone(), self.rhs)
    }
}

impl fmt::Display for Afd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} -> {} (err={:.6})", self.lhs, self.rhs, self.error)
    }
}

/// Computes Desbordante's exact `Fletcher16` regression hash over sorted FD JSON.
pub fn fletcher16_json(fds: &[Fd]) -> u32 {
    let mut parts: Vec<String> = fds.iter().map(Fd::to_desbordante_json).collect();
    parts.sort();
    let json = format!("{{\"fds\": [{}]}}", parts.join(","));
    let (mut sum1, mut sum2) = (0u32, 0u32);
    for b in json.bytes() {
        sum1 = (sum1 + u32::from(b)) % 255;
        sum2 = (sum2 + sum1) % 255;
    }
    (sum2 << 8) | sum1
}
