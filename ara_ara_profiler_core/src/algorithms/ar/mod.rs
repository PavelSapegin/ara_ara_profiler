//! Association Rule (AR) discovery algorithms.

pub mod apriori;

use std::fmt;

pub use apriori::{AprioriConfig, AprioriEngine, FrequentItemset};

/// Association rule `lhs => rhs` with measured support and confidence.
#[derive(Debug, Clone, PartialEq)]
pub struct AssociationRule {
    /// Antecedent item names (sorted).
    pub lhs: Vec<String>,
    /// Consequent item names (sorted).
    pub rhs: Vec<String>,
    /// Rule support `P(lhs ∪ rhs)` in `[0.0, 1.0]`.
    pub support: f64,
    /// Rule confidence `P(rhs | lhs) = support(lhs ∪ rhs) / support(lhs)`.
    pub confidence: f64,
}

impl fmt::Display for AssociationRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{{{}}} => {{{}}} (sup={:.4}, conf={:.4})",
            self.lhs.join(", "),
            self.rhs.join(", "),
            self.support,
            self.confidence
        )
    }
}
