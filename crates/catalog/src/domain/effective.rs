//! Why a principal holds a privilege (getEffectivePermissions). OpenFGA
//! decides whether a privilege is effective; this module only explains it,
//! from the securable's ancestry, its direct grants and owners, following
//! the rules authz/model.fga encodes (business-spec privileges,
//! ownership_rules, actors.metastore_admin).

use std::collections::BTreeMap;

use lake_kernel::domain::Grant;

use super::{Privilege, SecurableKind};

/// One level of a securable's ancestry; the securable itself comes first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    pub kind: SecurableKind,
    pub full_name: String,
    /// None for the metastore, which has admins rather than an owner.
    pub owner: Option<String>,
    pub grants: Vec<Grant>,
}

/// How a principal name in a grant or an ownership stands for the subject.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holder {
    Itself,
    /// Through membership (direct or nested) of the group with this name.
    Group(String),
}

/// The subject whose privileges are explained.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Subject {
    /// Every name of the ancestry that stands for the subject.
    pub holders: BTreeMap<String, Holder>,
    /// The metastore's name when the subject administers it.
    pub metastore_admin: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    /// A grant on the securable to the subject itself.
    Direct,
    /// A grant on the securable to a group the subject belongs to.
    Group,
    /// A grant on an ancestor, passed down.
    Inherited,
    /// Owning the securable, or (MANAGE only) an ancestor.
    Ownership,
    MetastoreAdmin,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SourceKind::Direct => "DIRECT",
            SourceKind::Group => "GROUP",
            SourceKind::Inherited => "INHERITED",
            SourceKind::Ownership => "OWNERSHIP",
            SourceKind::MetastoreAdmin => "METASTORE_ADMIN",
        }
    }
}

/// One reason the subject holds a privilege.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub kind: SourceKind,
    /// The privilege granted, when a grant is the reason (ALL PRIVILEGES,
    /// USE CATALOG / MANAGE for BROWSE, or BROWSE for READ METADATA, differ
    /// from the effective one).
    pub granted: Option<Privilege>,
    /// The group the subject holds it through.
    pub group: Option<String>,
    /// Where the grant, ownership or admin role sits.
    pub securable: SecurableKind,
    pub full_name: String,
}

/// An effective privilege and every reason found for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectivePrivilege {
    pub privilege: Privilege,
    pub sources: Vec<Source>,
}

/// Privileges granted on a level of kind `level` that confer `p` on the
/// securable (`own`: the level is the securable itself).
fn conferring(p: Privilege, level: SecurableKind, own: bool) -> Vec<Privilege> {
    let mut out = Vec::new();
    if !p.applies_to().contains(&level) {
        return out;
    }
    out.push(p);
    let all = Privilege::AllPrivileges;
    if all.applies_to().contains(&level) && !p.outside_all_privileges() {
        out.push(all);
    }
    if own && p == Privilege::Browse {
        out.extend([Privilege::UseCatalog, Privilege::Manage]);
    }
    // BROWSE on a catalog shows every child's metadata (AC-PERM-05).
    if p == Privilege::ReadMetadata && level == SecurableKind::Catalog {
        out.push(Privilege::Browse);
    }
    out
}

fn grant_sources(p: Privilege, level: &Level, own: bool, who: &Subject, out: &mut Vec<Source>) {
    let conferring = conferring(p, level.kind, own);
    for g in &level.grants {
        let Some(holder) = who.holders.get(&g.principal) else {
            continue;
        };
        let Some(granted) = Privilege::parse(&g.privilege)
            .ok()
            .filter(|x| conferring.contains(x))
        else {
            continue;
        };
        let (kind, group) = match holder {
            _ if !own => (SourceKind::Inherited, group_of(holder)),
            Holder::Itself => (SourceKind::Direct, None),
            Holder::Group(name) => (SourceKind::Group, Some(name.clone())),
        };
        out.push(Source {
            kind,
            granted: Some(granted),
            group,
            securable: level.kind,
            full_name: level.full_name.clone(),
        });
    }
}

fn group_of(holder: &Holder) -> Option<String> {
    match holder {
        Holder::Itself => None,
        Holder::Group(name) => Some(name.clone()),
    }
}

/// The owner holds every privilege on the object except the explicit-only
/// ones; owning a container gives MANAGE on everything below it.
fn owner_source(p: Privilege, level: &Level, own: bool, who: &Subject) -> Option<Source> {
    let holder = who.holders.get(level.owner.as_ref()?)?;
    let applies = if own {
        !p.explicit_only()
    } else {
        p == Privilege::Manage
    };
    applies.then(|| Source {
        kind: SourceKind::Ownership,
        granted: None,
        group: group_of(holder),
        securable: level.kind,
        full_name: level.full_name.clone(),
    })
}

/// Metastore admins create catalogs and manage (so browse) everything in it.
fn admin_source(p: Privilege, target: SecurableKind, who: &Subject) -> Option<Source> {
    let metastore = who.metastore_admin.as_ref()?;
    let applies = match target {
        SecurableKind::Metastore => p == Privilege::CreateCatalog,
        SecurableKind::Catalog => matches!(p, Privilege::Manage | Privilege::Browse),
        _ => p == Privilege::Manage,
    };
    applies.then(|| Source {
        kind: SourceKind::MetastoreAdmin,
        granted: None,
        group: None,
        securable: SecurableKind::Metastore,
        full_name: metastore.clone(),
    })
}

/// Every reason `who` holds `p` on `chain[0]`, nearest first.
pub fn explain(p: Privilege, chain: &[Level], who: &Subject) -> Vec<Source> {
    let mut out = Vec::new();
    for (i, level) in chain.iter().enumerate() {
        grant_sources(p, level, i == 0, who, &mut out);
        out.extend(owner_source(p, level, i == 0, who));
    }
    if let Some(target) = chain.first() {
        out.extend(admin_source(p, target.kind, who));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(principal: &str, privilege: &str) -> Grant {
        Grant {
            principal: principal.into(),
            privilege: privilege.into(),
        }
    }

    fn chain() -> Vec<Level> {
        vec![
            Level {
                kind: SecurableKind::Table,
                full_name: "c.s.t".into(),
                owner: Some("olga".into()),
                grants: vec![grant("bob", "ALL PRIVILEGES")],
            },
            Level {
                kind: SecurableKind::Schema,
                full_name: "c.s".into(),
                owner: Some("eng".into()),
                grants: vec![grant("eng", "SELECT"), grant("carol", "SELECT")],
            },
            Level {
                kind: SecurableKind::Catalog,
                full_name: "c".into(),
                owner: Some("olga".into()),
                grants: vec![grant("bob", "USE CATALOG")],
            },
        ]
    }

    fn bob() -> Subject {
        Subject {
            holders: [
                ("bob".to_string(), Holder::Itself),
                ("eng".to_string(), Holder::Group("eng".into())),
            ]
            .into(),
            metastore_admin: None,
        }
    }

    #[test]
    fn grants_groups_ancestors_and_ownership_are_named() {
        let select = explain(Privilege::Select, &chain(), &bob());
        let kinds: Vec<_> = select.iter().map(|s| (s.kind, s.granted)).collect();
        assert_eq!(
            kinds,
            vec![
                (SourceKind::Direct, Some(Privilege::AllPrivileges)),
                (SourceKind::Inherited, Some(Privilege::Select)),
            ]
        );
        assert_eq!(select[1].group.as_deref(), Some("eng"));
        assert_eq!(select[1].full_name, "c.s");
        let manage = explain(Privilege::Manage, &chain(), &bob());
        assert_eq!(manage.len(), 1, "ALL PRIVILEGES never confers MANAGE");
        assert_eq!(
            (manage[0].kind, manage[0].full_name.as_str()),
            (SourceKind::Ownership, "c.s")
        );
        assert_eq!(manage[0].group.as_deref(), Some("eng"));
    }

    #[test]
    fn explicit_only_privileges_need_an_explicit_grant() {
        let mut who = bob();
        who.holders.insert("olga".into(), Holder::Itself);
        let mut c = chain();
        c[0].kind = SecurableKind::Schema;
        assert!(explain(Privilege::ExternalUseSchema, &c, &who).is_empty());
        c[0].grants.push(grant("bob", "EXTERNAL USE SCHEMA"));
        assert_eq!(explain(Privilege::ExternalUseSchema, &c, &who).len(), 1);
    }

    #[test]
    fn browse_follows_use_catalog_manage_and_admins() {
        let c = vec![chain().remove(2)];
        let mut who = bob();
        who.metastore_admin = Some("dev".into());
        let browse = explain(Privilege::Browse, &c, &who);
        let kinds: Vec<_> = browse.iter().map(|s| s.kind).collect();
        assert_eq!(kinds, vec![SourceKind::Direct, SourceKind::MetastoreAdmin]);
        assert_eq!(browse[0].granted, Some(Privilege::UseCatalog));
    }

    #[test]
    fn browse_on_the_catalog_explains_child_metadata() {
        let mut c = chain();
        c[2].grants.push(grant("bob", "BROWSE"));
        let meta = explain(Privilege::ReadMetadata, &c, &bob());
        let kinds: Vec<_> = meta.iter().map(|s| (s.kind, s.granted)).collect();
        assert_eq!(
            kinds,
            vec![(SourceKind::Inherited, Some(Privilege::Browse))]
        );
    }

    #[test]
    fn schema_objects_inherit_like_tables() {
        let mut c = chain();
        c[0].kind = SecurableKind::Volume;
        c[0].full_name = "c.s.v".into();
        c[0].owner = Some("bob".into());
        c[0].grants = vec![grant("bob", "ALL PRIVILEGES")];
        c[1].grants = vec![grant("eng", "READ VOLUME")];
        let read = explain(Privilege::ReadVolume, &c, &bob());
        let kinds: Vec<_> = read.iter().map(|s| (s.kind, s.granted)).collect();
        assert_eq!(
            kinds,
            vec![
                (SourceKind::Direct, Some(Privilege::AllPrivileges)),
                (SourceKind::Ownership, None),
                (SourceKind::Inherited, Some(Privilege::ReadVolume)),
            ]
        );
        assert_eq!(read[2].full_name, "c.s");
        // EXECUTE on a function: from the schema's grant to a group.
        c[0].kind = SecurableKind::Function;
        c[0].owner = Some("olga".into());
        c[0].grants.clear();
        c[1].grants = vec![grant("eng", "EXECUTE")];
        let execute = explain(Privilege::Execute, &c, &bob());
        assert_eq!(execute.len(), 1);
        assert_eq!(execute[0].kind, SourceKind::Inherited);
        assert_eq!(execute[0].group.as_deref(), Some("eng"));
    }
}
