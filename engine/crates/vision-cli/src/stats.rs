//! Small, shared latency summaries.
//!
//! Every report uses the same percentile rule: sort, then take the nearest rank
//! at `round((n - 1) * fraction)`. It is deterministic, needs no floating-point
//! interpolation, and is what the engine's published numbers use.

use serde::Serialize;

/// Nearest-rank percentile of a slice. `values` is copied, never reordered in
/// the caller. An empty slice is zero, never a silent NaN.
pub fn percentile(values: &[f64], fraction: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let fraction = fraction.clamp(0.0, 1.0);
    let index = ((sorted.len() - 1) as f64 * fraction).round() as usize;
    sorted[index]
}

/// Mean and p50/p95/p99 for one set of samples, in milliseconds.
#[derive(Debug, Default, Clone, Copy, Serialize)]
pub struct Latency {
    pub mean: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
}

impl Latency {
    pub fn from(values: &[f64]) -> Self {
        if values.is_empty() {
            return Self::default();
        }
        Self {
            mean: values.iter().sum::<f64>() / values.len() as f64,
            p50: percentile(values, 0.50),
            p95: percentile(values, 0.95),
            p99: percentile(values, 0.99),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_use_nearest_rank() {
        let values: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(percentile(&values, 0.50), 51.0);
        assert_eq!(percentile(&values, 0.95), 95.0);
        assert_eq!(percentile(&values, 0.99), 99.0);
        assert_eq!(percentile(&values, 0.0), 1.0);
        assert_eq!(percentile(&values, 1.0), 100.0);
    }

    #[test]
    fn one_sample_and_no_samples_are_defined() {
        assert_eq!(percentile(&[7.5], 0.95), 7.5);
        assert_eq!(percentile(&[], 0.95), 0.0);
        let latency = Latency::from(&[7.5]);
        assert_eq!(latency.p50, 7.5);
        assert_eq!(latency.mean, 7.5);
        assert_eq!(Latency::default().p50, 0.0);
    }

    #[test]
    fn summaries_do_not_reorder_the_caller_samples() {
        let values = [3.0, 1.0, 2.0];
        let _ = Latency::from(&values);
        assert_eq!(values, [3.0, 1.0, 2.0]);
    }
}
