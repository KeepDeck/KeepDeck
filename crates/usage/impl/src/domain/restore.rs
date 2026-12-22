//! What is still to be done for a restore that was cut short. A restore
//! builds the backup's copy beside the store, checks it whole, and only then
//! names it: from there on it is finished, by whoever comes next, unless the
//! disk changed the copy since.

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

#[cfg(test)]
mod tests {
    use super::*;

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
