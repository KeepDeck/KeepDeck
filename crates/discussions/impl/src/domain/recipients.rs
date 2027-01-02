//! Whom a publication notifies. An agent may name a teammate by role. The
//! role stands for the one member of the agent's own team who holds it now.
//! From then on the request carries that exact assignment: the commit checks
//! it again and never looks for whoever has the role by then.
use super::storage::MAX_RECIPIENTS;
use keepdeck_discussions_api::Author;

/// One team in one life of its workspace.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Team {
    pub workspace: String,
    pub instance: String,
    pub id: String,
}

/// What a role is unique in. The host finds holders by it, in an index made
/// once for each snapshot of the running members.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    pub team: Team,
    pub role: String,
}

pub struct Holder {
    assignment_uuid: String,
    alone: bool,
}

impl Holder {
    pub fn new(assignment_uuid: String) -> Self {
        Self {
            assignment_uuid,
            alone: true,
        }
    }

    /// Someone else has the same place, so it names neither.
    pub fn joined(&mut self) {
        self.alone = false;
    }
}

pub enum Addressee {
    User,
    Assignment(String),
    /// A teammate's address, such as impl-1.
    Role(String),
}

/// Recipients as the agent wrote them.
#[derive(Default)]
pub struct Addressees {
    list: Vec<Addressee>,
    by_role: bool,
}

impl Addressees {
    /// False when a list with a role has too many. Until its first role a
    /// list is not limited: without one it may repeat a publication older
    /// than the limit, so the store looks for the receipt first.
    pub fn add(&mut self, who: Addressee) -> bool {
        self.by_role |= matches!(who, Addressee::Role(_));
        self.list.push(who);
        !self.by_role || self.list.len() <= MAX_RECIPIENTS
    }

    /// None when a role has no holder in this team, or more than one.
    pub fn resolve<'a>(
        self,
        team: &Team,
        holder: impl Fn(&Place) -> Option<&'a Holder>,
    ) -> Option<Vec<Author>> {
        self.list
            .into_iter()
            .map(|who| {
                let assignment_uuid = match who {
                    Addressee::User => return Some(Author::User),
                    Addressee::Assignment(uuid) => uuid,
                    Addressee::Role(role) => {
                        let team = team.clone();
                        let found = holder(&Place { team, role })?;
                        found.alone.then(|| found.assignment_uuid.clone())?
                    }
                };
                Some(Author::Agent { assignment_uuid })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_role_names_the_only_holder_in_the_same_team() {
        let own = Team {
            workspace: "ws".into(),
            instance: "one".into(),
            id: "team".into(),
        };
        let mut holder = Holder::new("mine".into());
        let find = |holder: &Holder| {
            let mut to = Addressees::default();
            assert!(to.add(Addressee::Role("impl-1".into())));
            to.resolve(&own, |place| {
                (place.team == own && place.role == "impl-1").then_some(holder)
            })
        };
        let mine = Author::Agent {
            assignment_uuid: "mine".into(),
        };
        assert_eq!(find(&holder), Some(vec![mine]));
        holder.joined();
        assert_eq!(find(&holder), None);
    }

    #[test]
    fn only_a_list_with_a_role_is_limited_before_the_receipt_is_looked_up() {
        let mut old = Addressees::default();
        assert!((0..=MAX_RECIPIENTS).all(|_| old.add(Addressee::User)));
        assert!(!old.add(Addressee::Role("impl-1".into())));

        let mut new = Addressees::default();
        assert!(new.add(Addressee::Role("impl-1".into())));
        assert!((1..MAX_RECIPIENTS).all(|_| new.add(Addressee::User)));
        assert!(!new.add(Addressee::User));
    }
}
