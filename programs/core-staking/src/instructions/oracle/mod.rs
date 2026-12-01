//! Task 2: Oracle external plugin that blocks transfers outside 09:00 to 17:00 UTC.
pub mod crank_oracle;
pub mod init_oracle;
pub mod transfer_nft;

pub use crank_oracle::*;
pub use init_oracle::*;
pub use transfer_nft::*;

use crate::{constants::*, state::ExternalResult};

/// Seconds since 00:00 UTC.
fn second_of_day(now: i64) -> i64 {
    now.rem_euclid(86_400)
}

/// Transfer result for a time: Pass (no objection) inside 09:00 to 17:00 UTC, Rejected outside.
pub fn transfer_result_at(now: i64) -> ExternalResult {
    let s = second_of_day(now);
    if (OPEN_SECOND..CLOSE_SECOND).contains(&s) {
        ExternalResult::Pass
    } else {
        ExternalResult::Rejected
    }
}

/// True in the first CRANK_WINDOW_SECONDS after 09:00 or after 17:00 UTC.
pub fn in_crank_window(now: i64) -> bool {
    let s = second_of_day(now);
    (OPEN_SECOND..OPEN_SECOND + CRANK_WINDOW_SECONDS).contains(&s)
        || (CLOSE_SECOND..CLOSE_SECOND + CRANK_WINDOW_SECONDS).contains(&s)
}
