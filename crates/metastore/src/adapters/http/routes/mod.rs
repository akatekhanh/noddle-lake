//! The route tables, by area. Each entry matches an operation of
//! contracts/openapi.yaml#paths; `all_routes()` serves them all.

mod catalog;
mod compute;
mod lake;
mod platform;

use super::Route;

/// The operations of every area but phase 9 (see `phase9::ROUTES9`).
pub fn tables() -> [&'static [Route]; 4] {
    [
        catalog::ROUTES,
        lake::ROUTES,
        compute::ROUTES,
        platform::ROUTES,
    ]
}
