//! Domain rule violations. The application maps every one of them to a
//! business-spec error (INVALID_PARAMETER_VALUE).

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    #[error("invalid name {0:?}: {1}")]
    InvalidName(String, &'static str),
    #[error("unknown privilege {0:?}")]
    UnknownPrivilege(String),
    #[error("unknown securable type {0:?}")]
    UnknownSecurable(String),
    #[error("{privilege} does not apply to {securable}")]
    PrivilegeNotApplicable {
        privilege: String,
        securable: String,
    },
    #[error("unknown permission level {0:?}")]
    UnknownAclLevel(String),
    #[error("cannot {action} a job that is {from}")]
    IllegalTransition { action: &'static str, from: String },
    #[error("{0}")]
    Invalid(String),
}
