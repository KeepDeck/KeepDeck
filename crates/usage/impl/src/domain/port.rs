//! What the machines need of the world beside their store.

use super::prices::Answer;

/// The makers' prices, where they are published.
pub trait PriceList: Send + Sync + 'static {
    /// The list, unless it is still the one of `etag`.
    fn look(&self, etag: Option<&str>) -> Result<Answer, String>;
}
