use super::*;
use keepdeck_calendar::Clock;
use keepdeck_fsm::Work;

fn zone(name: &str) -> Zone {
    Zone::named(name).unwrap()
}

/// In December 2026, by a clock in UTC.
fn at(day: i8, hour: i8, minute: i8) -> i64 {
    date(day).at(Clock::new(hour, minute).unwrap(), &zone("UTC")).unwrap()
}

fn date(day: i8) -> Day {
    Day::new(2026, 12, day).unwrap()
}

fn seen(reports: &[i64]) -> Days {
    let reports: Vec<f64> = reports.iter().map(|at| *at as f64).collect();
    days(&reports, at(31, 0, 0), &zone("UTC"))
}

fn held(reports: &[i64]) -> Read<Filed> {
    Read::Held(Filed::Days(seen(reports)))
}

/// The machine beside a disk.
struct Run {
    state: State,
    file: Read<Filed>,
    writable: bool,
    keeps: bool,
    done: Vec<Effect>,
    writes: usize,
}

impl Run {
    fn on(file: Read<Filed>) -> Run {
        let mut run = Run { state: State::started(), file, writable: true, keeps: true, done: Vec::new(), writes: 0 };
        run.settle();
        run
    }

    fn report(&mut self, reports: &[i64]) -> &mut Run {
        self.send(Event::Reported(seen(reports)))
    }

    fn send(&mut self, event: Event) -> &mut Run {
        self.hear(event);
        self.settle();
        self
    }

    /// Every wait of at most `up_to` is over once.
    fn wait(&mut self, up_to: Duration) -> &mut Run {
        let due = |work: Work<Effect, Event>| if let Work::After(delay, event) = work { (delay <= up_to).then_some(event) } else { None };
        let due: Vec<Event> = work(&self.state).into_iter().filter_map(due).collect();
        due.into_iter().for_each(|event| self.hear(event));
        self.settle();
        self
    }

    fn hear(&mut self, event: Event) {
        self.state = update(&self.state, event).state.unwrap_or_else(|| self.state.clone());
    }

    fn settle(&mut self) {
        for _ in 0..100 {
            let new = |work: Work<Effect, Event>| if let Work::Run(effect) = work { Some(effect).filter(|effect| !self.done.contains(effect)) } else { None };
            let Some(effect) = work(&self.state).into_iter().find_map(new) else { return };
            self.done.push(effect.clone());
            let event = match effect {
                Effect::Read { ticket } => Event::Read { ticket, file: self.file.clone() },
                Effect::KeepDamaged { ticket } => Event::DamagedKept { ticket, kept_as: self.keeps.then(|| "unreadable".into()) },
                Effect::Write { ticket, days } => {
                    if self.writable {
                        self.file = Read::Held(Filed::Days(days));
                        self.writes += 1;
                    }
                    Event::Written { ticket, landed: self.writable }
                }
            };
            self.hear(event);
        }
        panic!("it does not come to rest");
    }
}

#[test]
fn every_day_of_a_message_is_kept_with_its_earliest_and_latest_report() {
    let of = days(&[at(19, 9, 0), at(22, 23, 0), at(20, 8, 0), at(22, 0, 30), at(22, 12, 0)].map(|at| at as f64), at(23, 0, 0), &zone("UTC"));
    let one = |day, first, last| (date(day), Reports { first, last });
    assert_eq!(of, Days::from([one(19, at(19, 9, 0), at(19, 9, 0)), one(20, at(20, 8, 0), at(20, 8, 0)), one(22, at(22, 0, 30), at(22, 23, 0))]));
}

#[test]
fn a_report_without_a_time_is_no_day_and_one_dated_ahead_is_today() {
    let now = at(22, 14, 0);
    assert_eq!(days(&[0.0, -1.0, 0.5, f64::NAN, f64::INFINITY], now, &zone("UTC")), Days::new());
    assert_eq!(days(&[at(23, 9, 0) as f64], now, &zone("UTC")), Days::from([(date(22), Reports { first: now, last: now })]));
}

/// 22 December in Moscow began and ended in UTC on two days.
#[test]
fn both_days_a_day_becomes_in_another_zone_have_a_report() {
    let of = days(&[at(21, 21, 30), at(22, 10, 0), at(22, 20, 0)].map(|at| at as f64), at(23, 0, 0), &zone("Europe/Moscow"));
    let [(day, Reports { first, last })] = of.into_iter().collect::<Vec<_>>()[..] else { panic!("one day in Moscow") };
    assert_eq!((day, Day::of(first, &zone("UTC")), Day::of(last, &zone("UTC"))), (date(22), Some(date(21)), Some(date(22))));
}

#[test]
fn a_new_day_is_written_at_once_and_a_later_report_of_it_after_five_minutes() {
    let mut run = Run::on(Read::Missing);
    assert_eq!((run.file.clone(), run.state.days()), (Read::Missing, Some(&Days::new())));
    run.report(&[at(21, 9, 0)]);
    assert_eq!(run.file, held(&[at(21, 9, 0)]));
    run.report(&[at(21, 9, 1)]).report(&[at(21, 9, 2)]).wait(REST - Duration::from_secs(1));
    assert_eq!((run.writes, run.state.days()), (1, Some(&seen(&[at(21, 9, 0), at(21, 9, 2)]))), "it is known at once");
    run.wait(REST);
    assert_eq!((run.writes, run.file.clone()), (2, held(&[at(21, 9, 0), at(21, 9, 2)])));
    run.report(&[at(21, 9, 3)]).report(&[at(22, 0, 1)]);
    assert_eq!((run.writes, run.file.clone()), (3, held(&[at(21, 9, 0), at(21, 9, 3), at(22, 0, 1)])));
    run.wait(REST).wait(REST).report(&[at(22, 0, 1)]);
    assert_eq!(run.writes, 3, "nothing is new");
}

#[test]
fn no_day_of_the_file_is_lost_and_what_was_reported_before_it_was_read_joins() {
    let mut run = Run::on(Read::Refused);
    run.report(&[at(21, 9, 0), at(22, 9, 0)]).wait(REST);
    assert_eq!((run.state.days(), run.state.trouble(), run.file.clone()), (None, Some(Trouble::Unreadable), Read::Refused));
    run.file = held(&[at(20, 9, 0), at(21, 8, 0)]);
    run.wait(REST);
    assert_eq!((run.file.clone(), run.state.trouble()), (held(&[at(20, 9, 0), at(21, 8, 0), at(21, 9, 0), at(22, 9, 0)]), None));
}

#[test]
fn a_damaged_file_is_kept_before_it_is_written_over() {
    let mut run = Run::on(Read::NotUnderstood);
    run.report(&[at(21, 9, 0)]);
    assert_eq!((run.file.clone(), run.state.trouble()), (held(&[at(21, 9, 0)]), Some(Trouble::Damaged { kept_as: "unreadable".into() })));
    let mut run = Run::on(Read::NotUnderstood);
    run.keeps = false;
    let mut again = Run { state: State::started(), done: Vec::new(), ..run };
    again.settle();
    again.report(&[at(21, 9, 0)]).wait(REST);
    assert_eq!((again.file.clone(), again.state.trouble()), (Read::NotUnderstood, Some(Trouble::NotWritten)));
    assert_eq!(again.state.days(), Some(&seen(&[at(21, 9, 0)])));
}

#[test]
fn a_file_of_a_newer_build_is_left_as_it_is() {
    let mut run = Run::on(Read::Held(Filed::Newer));
    run.report(&[at(21, 9, 0)]).wait(REST);
    assert_eq!((run.file.clone(), run.writes, run.state.trouble()), (Read::Held(Filed::Newer), 0, Some(Trouble::NotWritten)));
    assert_eq!(run.state.days(), Some(&seen(&[at(21, 9, 0)])), "what this run hears counts all the same");
}

#[test]
fn a_day_that_could_not_be_written_is_written_later() {
    let mut run = Run::on(Read::Missing);
    run.writable = false;
    run.report(&[at(21, 9, 0)]);
    assert_eq!(run.state.trouble(), Some(Trouble::NotWritten));
    run.writable = true;
    run.wait(REST);
    assert_eq!((run.file.clone(), run.state.trouble()), (held(&[at(21, 9, 0)]), None));
}
