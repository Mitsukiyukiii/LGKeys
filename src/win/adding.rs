use super::*;
use crate::add::{Adding, Found, Known, Stopped};

#[derive(Default)]
pub(super) struct Search {
    found: Vec<Found>,
    chosen: Option<Found>,
    repair: Option<String>,
}

fn row(tv: &Found) -> FoundTv {
    FoundTv {
        name: tv.name.as_str().into(),
        ip: tv.ip.to_string().into(),
        status: match tv.known {
            Some(Known::Own) => "Added",
            Some(Known::Companion) => "Via Companion",
            None => "",
        }
        .into(),
    }
}

impl Search {
    fn choose(&mut self, index: i32) -> Option<&Found> {
        let tv = self.found.get(usize::try_from(index).ok()?)?;
        if tv.known.is_some() {
            return None;
        }
        self.repair = None;
        self.chosen = Some(tv.clone());
        self.chosen.as_ref()
    }
}

fn step(state: &Adding) -> AddStep {
    match state {
        Adding::Searching => AddStep::Searching,
        Adding::Found(list) if list.is_empty() => AddStep::None,
        Adding::Found(_) => AddStep::Found,
        Adding::BadAddress => AddStep::BadAddress,
        Adding::Connecting => AddStep::Connecting,
        Adding::Accept => AddStep::Accept,
        Adding::Paired(_) | Adding::Stopped(Stopped::Cancelled) => AddStep::Closed,
        Adding::Stopped(Stopped::Declined) => AddStep::Declined,
        Adding::Stopped(Stopped::TimedOut) => AddStep::TimedOut,
        Adding::Stopped(Stopped::Refused) => AddStep::Refused,
        Adding::Stopped(Stopped::NoAnswer) => AddStep::NoAnswer,
        Adding::Stopped(Stopped::NotSaved) => AddStep::NotSaved,
        Adding::Stopped(Stopped::CheckSaved) => AddStep::CheckSaved,
    }
}

impl App {
    pub(super) fn pairing_status(&self, panel: &Panel) {
        let options = self.options.borrow();
        let tv = options.get(self.ui.get_tv() as usize);
        self.ui.set_setup(panel.help().is_some());
        self.ui
            .set_first_tv(panel.help() == Some(Help::AddTv) && tv.is_none());
        let repair = panel.status == Status::Failed(Failure::PairAgain)
            && tv.is_some_and(|tv| tv.own && self.tvs.can_pair(&tv.macs, Some(&tv.id)));
        self.ui.set_can_repair(repair);
        let note = match (panel.status, tv) {
            (Status::Failed(Failure::PairAgain), _) if repair => "Pairing lost",
            (Status::Failed(Failure::Start), _) => "LGTV Companion can’t start",
            (Status::Failed(Failure::NoCompanion), _) => "This TV needs LGTV Companion",
            (Status::Failed(Failure::PairAgain), Some(tv))
                if !tv.own && self.tvs.load().is_ok_and(|(id, _)| id == tv.id) =>
            {
                "Select this TV again to reconnect"
            }
            (Status::Failed(Failure::PairAgain | Failure::NotPaired), Some(tv)) if !tv.own => {
                "Check this TV in LGTV Companion"
            }
            (Status::Failed(Failure::PairAgain), _) => "Check saved TVs before pairing",
            _ => "",
        };
        self.ui.set_pairing_note(note.into());
    }

    pub(super) fn connect_adding(&'static self) {
        self.ui.on_search_tvs(|| self.adder.search());
        self.ui.on_look_up_tv(|text| self.adder.look_up(&text));
        self.ui.on_pair_tv(|index| {
            let mut search = self.adding.borrow_mut();
            if let Some(tv) = search.choose(index) {
                self.ui.set_adding(tv.name.as_str().into());
                self.adder.pair(tv);
            }
        });
        self.ui.on_pair_again(|| {
            if !self.ui.get_can_repair() || self.ui.get_add_step() != AddStep::Closed {
                return;
            }
            let options = self.options.borrow();
            let Some(tv) = options.get(self.ui.get_tv() as usize).filter(|tv| tv.own) else {
                return;
            };
            let alias = self.ui.get_alias();
            self.ui.set_adding(if alias.is_empty() {
                tv.name.as_str().into()
            } else {
                alias
            });
            self.adding.borrow_mut().repair = Some(tv.id.clone());
            self.adder.pair_again(&tv.id);
        });
        self.ui.on_retry_pairing(|| {
            let search = self.adding.borrow();
            if let Some(id) = &search.repair {
                self.adder.pair_again(id);
            } else if let Some(tv) = &search.chosen {
                self.adder.pair(tv);
            } else {
                self.adder.search();
            }
        });
        self.ui.on_cancel_adding(|| self.cancel_adding());
        self.ui.set_can_add(true);
    }

    fn clear_search(&self) {
        self.adding.replace(Search::default());
        self.ui.set_found(ModelRc::default());
        self.ui.set_adding(Default::default());
    }

    pub(super) fn cancel_adding(&self) {
        self.adder.cancel();
        self.clear_search();
        self.ui.set_add_step(AddStep::Closed);
    }

    pub(super) unsafe fn progress(&self, job: usize, state: Adding) {
        // An acceptance just before Cancel is already saved. Respect a later
        // selection, and don't close a new search for an old result.
        if let Adding::Paired(id) = &state {
            self.show_tvs();
            if self.tvs.selected(id) {
                self.reconnect();
            }
        }
        if !self.adder.current(job) {
            return;
        }
        let next = step(&state);
        if matches!(next, AddStep::Searching | AddStep::Closed) {
            self.clear_search();
        }
        if let Adding::Found(list) = state {
            let rows: Vec<_> = list
                .iter()
                .map(|tv| {
                    let mut result = row(tv);
                    if tv.known.is_some() {
                        let alias = labels::load(&[tv.mac]).alias;
                        if !alias.is_empty() {
                            result.name = alias.into();
                        }
                    }
                    result
                })
                .collect();
            self.adding.borrow_mut().found = list;
            self.ui.set_found(ModelRc::new(VecModel::from(rows)));
        }
        self.ui.set_add_step(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found() -> Found {
        Found {
            name: "Den".into(),
            model: None,
            ip: crate::recovery::tests::OLD,
            mac: crate::recovery::tests::MAC,
            known: None,
        }
    }

    #[test]
    fn only_new_tvs_offer_pairing_in_search() {
        for (known, label) in [(Known::Own, "Added"), (Known::Companion, "Via Companion")] {
            let mut search = Search::default();
            search.found.push(Found {
                known: Some(known),
                ..found()
            });
            assert_eq!(row(&search.found[0]).status.as_str(), label);
            assert!(search.choose(0).is_none());
            assert!(search.chosen.is_none());
        }
        assert!(row(&found()).status.is_empty());
    }

    #[test]
    fn retry_keeps_the_chosen_result() {
        let other = Found {
            name: "Hall".into(),
            mac: crate::recovery::tests::OTHER,
            ..found()
        };
        let mut search = Search {
            found: vec![found(), other.clone()],
            ..Default::default()
        };
        assert_eq!(search.choose(1), Some(&other));
        assert!(search.choose(-1).is_none());
        assert!(search.choose(2).is_none());
        assert_eq!(search.chosen, Some(other));
    }

    #[test]
    fn every_result_has_a_screen() {
        for (state, screen) in [
            (Adding::Searching, AddStep::Searching),
            (Adding::Found(vec![]), AddStep::None),
            (Adding::Found(vec![found()]), AddStep::Found),
            (Adding::BadAddress, AddStep::BadAddress),
            (Adding::Connecting, AddStep::Connecting),
            (Adding::Accept, AddStep::Accept),
            (Adding::Paired("den".into()), AddStep::Closed),
        ] {
            assert_eq!(step(&state), screen);
        }
        for (reason, screen) in [
            (Stopped::Cancelled, AddStep::Closed),
            (Stopped::Declined, AddStep::Declined),
            (Stopped::TimedOut, AddStep::TimedOut),
            (Stopped::Refused, AddStep::Refused),
            (Stopped::NoAnswer, AddStep::NoAnswer),
            (Stopped::NotSaved, AddStep::NotSaved),
            (Stopped::CheckSaved, AddStep::CheckSaved),
        ] {
            assert_eq!(step(&Adding::Stopped(reason)), screen);
        }
    }
}
