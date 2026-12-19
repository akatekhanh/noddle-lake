//! Which principal a verified sign-in is (business-spec identity.rules):
//! the user whose verified email it is, or the user its subject is already
//! bound to. The first accepted sign-in binds the subject to the principal
//! for good, so a renamed or reused email never takes over another
//! principal; only active users of the account's directory sign in.

use uuid::Uuid;

use super::AuthError;
use super::claims::VerifiedIdentity;

/// A user of an account's directory, as the exchange sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryUser {
    pub id: Uuid,
    /// The principal name (userName).
    pub name: String,
    pub active: bool,
}

/// The principal of a sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// The subject was bound to this user before.
    Bound(DirectoryUser),
    /// First sign-in: bind the subject to this user, then go on.
    Bind(DirectoryUser),
}

impl Resolution {
    pub fn user(&self) -> &DirectoryUser {
        match self {
            Resolution::Bound(u) | Resolution::Bind(u) => u,
        }
    }
}

/// What the directory holds about one sign-in.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lookup<'a> {
    /// The user the token's (issuer, subject) is bound to.
    pub bound: Option<&'a DirectoryUser>,
    /// Users whose userName or email is the token's email.
    pub by_email: &'a [DirectoryUser],
    /// The subject the email's user is bound to for this issuer, if any.
    pub email_user_subject: Option<&'a str>,
}

fn denied(m: &str) -> AuthError {
    AuthError::Denied(m.to_string())
}

fn active(u: &DirectoryUser) -> Result<DirectoryUser, AuthError> {
    if u.active {
        Ok(u.clone())
    } else {
        Err(denied("the user is deactivated in this account"))
    }
}

/// The principal of `identity` from what the directory holds.
pub fn resolve(identity: &VerifiedIdentity, found: Lookup<'_>) -> Result<Resolution, AuthError> {
    // An unverified email names nobody.
    let by_email: &[DirectoryUser] = if identity.verified_email().is_some() {
        found.by_email
    } else {
        &[]
    };
    if by_email.len() > 1 {
        return Err(denied("more than one user of this account has this email"));
    }
    let candidate = by_email.first();
    if let Some(bound) = found.bound {
        if candidate.is_some_and(|c| c.id != bound.id) {
            return Err(denied("this sign-in is bound to another principal"));
        }
        return active(bound).map(Resolution::Bound);
    }
    if identity.verified_email().is_none() {
        return Err(AuthError::UnverifiedEmail);
    }
    let Some(user) = candidate else {
        return Err(denied("no user of this account has this email"));
    };
    if found
        .email_user_subject
        .is_some_and(|s| s != identity.subject)
    {
        return Err(denied("this user is bound to another sign-in"));
    }
    active(user).map(Resolution::Bind)
}

/// The staff member a staff-realm sign-in is: its user name, with a
/// verified email (the staff realm is ours; its user names are the staff
/// lists' names).
pub fn staff_name(identity: &VerifiedIdentity) -> Result<String, AuthError> {
    if identity.verified_email().is_none() {
        return Err(AuthError::UnverifiedEmail);
    }
    identity
        .username
        .clone()
        .filter(|u| !u.is_empty())
        .ok_or(AuthError::Claims("the staff token names no user"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(verified: bool) -> VerifiedIdentity {
        VerifiedIdentity {
            issuer: "iss".into(),
            subject: "s-1".into(),
            email: Some("ana@acme.example".into()),
            email_verified: verified,
            username: Some("ana".into()),
            amr: vec![],
        }
    }

    fn user(n: u128, active: bool) -> DirectoryUser {
        DirectoryUser {
            id: Uuid::from_u128(n),
            name: format!("u{n}"),
            active,
        }
    }

    #[test]
    fn first_sign_in_binds_the_verified_email_user() {
        let ana = [user(1, true)];
        let r = resolve(
            &id(true),
            Lookup {
                by_email: &ana,
                ..Lookup::default()
            },
        )
        .unwrap();
        assert_eq!(r, Resolution::Bind(ana[0].clone()));
    }

    #[test]
    fn a_bound_subject_signs_in_without_a_verified_email() {
        let ana = user(1, true);
        let r = resolve(
            &id(false),
            Lookup {
                bound: Some(&ana),
                ..Lookup::default()
            },
        )
        .unwrap();
        assert_eq!(r, Resolution::Bound(ana));
    }

    #[test]
    fn refusals() {
        let (ana, bob, off) = (user(1, true), user(2, true), user(3, false));
        let cases: Vec<(VerifiedIdentity, Lookup<'_>, AuthError)> = vec![
            (
                id(false),
                Lookup {
                    by_email: std::slice::from_ref(&ana),
                    ..Lookup::default()
                },
                AuthError::UnverifiedEmail,
            ),
            (
                id(true),
                Lookup::default(),
                denied("no user of this account has this email"),
            ),
            (
                id(true),
                Lookup {
                    by_email: std::slice::from_ref(&off),
                    ..Lookup::default()
                },
                denied("the user is deactivated in this account"),
            ),
            (
                id(true),
                Lookup {
                    bound: Some(&ana),
                    by_email: std::slice::from_ref(&bob),
                    ..Lookup::default()
                },
                denied("this sign-in is bound to another principal"),
            ),
            (
                id(true),
                Lookup {
                    by_email: std::slice::from_ref(&ana),
                    email_user_subject: Some("s-old"),
                    ..Lookup::default()
                },
                denied("this user is bound to another sign-in"),
            ),
            (
                id(false),
                Lookup {
                    bound: Some(&off),
                    ..Lookup::default()
                },
                denied("the user is deactivated in this account"),
            ),
        ];
        for (i, l, want) in cases {
            assert_eq!(resolve(&i, l).unwrap_err(), want);
        }
    }

    #[test]
    fn two_users_of_one_email_refuse_and_a_known_subject_passes() {
        let (ana, bob) = (user(1, true), user(2, true));
        let two = [ana.clone(), bob];
        assert!(
            resolve(
                &id(true),
                Lookup {
                    by_email: &two,
                    ..Lookup::default()
                }
            )
            .is_err()
        );
        // The same subject signing in again is not "another sign-in".
        let r = resolve(
            &id(true),
            Lookup {
                by_email: std::slice::from_ref(&ana),
                email_user_subject: Some("s-1"),
                ..Lookup::default()
            },
        );
        assert!(r.is_ok());
    }

    #[test]
    fn staff_need_a_verified_email_and_a_name() {
        assert_eq!(staff_name(&id(true)).unwrap(), "ana");
        assert_eq!(
            staff_name(&id(false)).unwrap_err(),
            AuthError::UnverifiedEmail
        );
        let nameless = VerifiedIdentity {
            username: None,
            ..id(true)
        };
        assert!(staff_name(&nameless).is_err());
    }
}
