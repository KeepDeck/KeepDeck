use super::*;

fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

#[test]
fn a_tick_not_taken_is_not_queued_again() {
    let (input, inputs) = mpsc::channel();
    let queue = TickQueue::new(input);
    queue.tick(ms(8));
    queue.tick(ms(16));
    assert!(matches!(inputs.try_recv(), Ok(Input::Tick(_))));
    assert!(inputs.try_recv().is_err(), "one tick queued at most");
    let _ = queue.taken();
    queue.tick(ms(24));
    assert!(matches!(inputs.try_recv(), Ok(Input::Tick(_))));
}

#[test]
fn a_tick_carries_its_refresh_s_time_and_is_taken_at_the_latest() {
    let (input, inputs) = mpsc::channel();
    let queue = TickQueue::new(input);
    queue.tick(ms(8));
    let Ok(Input::Tick(sent)) = inputs.try_recv() else {
        panic!("a tick");
    };
    assert_eq!(sent, FrameTick { at: ms(8) });

    queue.tick(ms(16));
    assert_eq!(
        queue.taken(),
        FrameTick { at: ms(16) },
        "taken late, the tick draws for the refresh after the one that queued it"
    );
    queue.tick(ms(24));
    assert!(matches!(inputs.try_recv(), Ok(Input::Tick(FrameTick { at })) if at == ms(24)));
}

#[test]
fn the_link_s_time_is_the_time_since_the_machine_started() {
    assert_eq!(uptime(1.25), ms(1250));
    assert_eq!(uptime(-1.0), Duration::ZERO);
    assert_eq!(uptime(f64::NAN), Duration::ZERO);
}
