use super::*;

#[test]
fn a_tick_not_taken_is_not_queued_again() {
    let (input, inputs) = mpsc::channel();
    let queue = TickQueue::new(input);
    queue.tick();
    queue.tick();
    assert!(matches!(inputs.try_recv(), Ok(Input::Tick)));
    assert!(inputs.try_recv().is_err(), "one tick queued at most");
    queue.taken();
    queue.tick();
    assert!(matches!(inputs.try_recv(), Ok(Input::Tick)));
}
