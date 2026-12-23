//! What is still to be done for a restore that was cut short. A restore
//! builds the backup's copy beside the store, checks it whole, and only then
//! names it: from there on it is finished, by whoever comes next, unless the
//! disk changed the copy since. And which copy to go back to stays, where
//! there are several from before a change of the store.

/// How a restore cut short is ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// The store goes aside and the copy takes its place. `anew`: a store
    /// was set aside for this restore already, so the one there was made
    /// since, and goes aside by itself.
    Finish { anew: bool },
    /// The copy is of no use, and the store was not touched yet.
    Keep,
    /// The copy is of no use, and the store went aside for it: it comes back.
    PutBack,
    /// The copy is of no use, and no store went aside for it: what lies
    /// there is an earlier restore's, and stays.
    Nothing,
}

/// `sound`: the copy is as it was when it was named. `store`: one is in its
/// place. `aside`: one was set aside for this very restore.
pub fn way(sound: bool, store: bool, aside: bool) -> Way {
    match (sound, store, aside) {
        (true, store, aside) => Way::Finish { anew: store && aside },
        (false, true, _) => Way::Keep,
        (false, false, true) => Way::PutBack,
        (false, false, false) => Way::Nothing,
    }
}

/// A copy of the store from before a change of ours.
#[derive(Clone, Debug, PartialEq)]
pub struct Copy {
    pub name: String,
    /// When it was last written to, unix ms.
    pub at: f64,
}

/// Of the copies there are the one that stays, and those that are too many
/// beside it. It is the one `made` for the change just done; where that is not
/// known any more, the newest. Not the highest number: one that was freed is
/// given out again. Only older ones are too many: where a backup was put back,
/// a newer copy holds usage that it lacks.
pub fn which_stays<'a>(copies: &'a [Copy], made: Option<&str>) -> Option<(&'a Copy, Vec<&'a Copy>)> {
    let newest = || copies.iter().max_by(|a, b| a.at.total_cmp(&b.at));
    let stays = copies.iter().find(|copy| Some(copy.name.as_str()) == made).or_else(newest)?;
    Some((stays, copies.iter().filter(|copy| copy.at < stays.at).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_of_the_last_change_stays_and_the_newest_where_nobody_knows_it() {
        let copy = |name: &str, at| Copy { name: name.into(), at };
        let copies = [copy("v3", 1.0), copy("v4", 9.0), copy("v4.2", 5.0)];
        let stays = |made| which_stays(&copies, made).map(|(stays, go)| (stays.name.as_str(), go.iter().map(|copy| copy.name.as_str()).collect::<Vec<_>>()));
        assert_eq!(stays(Some("v4.2")), Some(("v4.2", vec!["v3"])), "a backup was put back: the newer copy holds more");
        for made in [None, Some("gone")] {
            assert_eq!(stays(made), Some(("v4", vec!["v3", "v4.2"])));
        }
        assert_eq!(which_stays(&[], Some("v4")), None);
    }

    #[test]
    fn a_sound_copy_is_put_in_place_and_any_other_never() {
        for (store, aside, anew) in [(true, false, false), (false, true, false), (false, false, false), (true, true, true)] {
            assert_eq!(way(true, store, aside), Way::Finish { anew });
        }
        assert_eq!([way(false, true, false), way(false, true, true)], [Way::Keep; 2], "a store that is there is the one to go on with");
        assert_eq!(way(false, false, true), Way::PutBack);
        assert_eq!(way(false, false, false), Way::Nothing);
    }
}
