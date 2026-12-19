//! Application-level pieces every context shares: the error kinds, the
//! guard of declared checks, paging, and tuple subjects.

pub mod authz;
pub mod error;
pub mod freshness;
pub mod governance;
pub mod paging;
pub mod subjects;

pub use authz::{Declaration, Guard, Question};
pub use error::{AppError, AppResult, DependencyUnavailable, Missing, UNAVAILABLE_MESSAGE};
pub use governance::Governance;
pub use paging::{PageCursor, PageRequest};
