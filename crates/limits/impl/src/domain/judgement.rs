//! What is said of every known limit at one instant. It is made once, by
//! the machine of the readings, so whoever hears it says the same.

use super::forecast::Forecast;
use super::reading::LimitWindow;
use super::series::Read;

#[derive(Clone, Debug, PartialEq)]
pub struct Judgement {
    /// By the clock, in milliseconds since the epoch.
    pub at: i64,
    pub limits: Vec<Judged>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Judged {
    /// The same for as long as the limit is known, though its provider may
    /// come to name it otherwise.
    pub limit: LimitWindow,
    /// The last reading of it, its times no later than the judgement.
    pub read: Read,
    pub forecast: Forecast,
}
