//! Request-reply over a machine's events.
//!
//! A machine takes events and gives states and effects; it serves no
//! requests, and it should not. A caller at the edge — a Tauri command, an
//! MCP call — waits for one reply. This bridges the two the way RPC over a
//! broker does (RabbitMQ's `reply_to` and `correlation_id`, Kafka's
//! correlation header): the requester mints an id, registers a pending reply
//! under it BEFORE it sends, sends the event carrying the id, and waits. The
//! machine replies with an effect of its own naming the id; the feature's
//! handler hands it to [`PendingReplies::complete`], which finds the waiting
//! caller by the id, once.
//!
//! What the caller hears is one of three: the machine's reply (a refusal with
//! its code is a reply too), [`Response::NotSent`] — the event never reached
//! the machine, so nothing was done — or [`Response::Unanswered`] — the
//! machine went after the send without replying, so whether it was done is
//! not known here.
//!
//! A caller that stops waiting — its future dropped: the IPC caller left, a
//! timeout fired — takes its pending reply out of the table. The event already
//! sent is not taken back: as with a broker, one can stop listening for the
//! reply, never un-send the request. The machine's work runs to its end, and
//! its reply then finds nobody.

use crate::Runtime;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::oneshot;

/// What the caller of [`Requester::request`] hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Response<A> {
    /// The machine's reply — a refusal with its code included.
    Replied(A),
    /// The event never reached the machine: nothing was done.
    NotSent,
    /// The event was sent, and the machine went without replying.
    Unanswered,
}

/// The replies still awaited, by correlation id: the requester registers
/// them, the feature's handler completes them.
pub struct PendingReplies<K, A>(Arc<Mutex<HashMap<K, oneshot::Sender<A>>>>);

impl<K, A> Clone for PendingReplies<K, A> {
    fn clone(&self) -> Self {
        PendingReplies(Arc::clone(&self.0))
    }
}

impl<K, A> Default for PendingReplies<K, A> {
    fn default() -> Self {
        PendingReplies(Arc::new(Mutex::new(HashMap::new())))
    }
}

impl<K: Copy + Eq + Hash, A> PendingReplies<K, A> {
    /// The machine's reply to `id`, handed to its caller — once. True when
    /// somebody was still waiting for it.
    pub fn complete(&self, id: K, reply: A) -> bool {
        let waiting = self.table().remove(&id);
        waiting.is_some_and(|waiting| waiting.send(reply).is_ok())
    }

    /// Register `id` before its event is sent, so its reply can never come
    /// first. The registration lasts as long as the returned guard.
    fn register(&self, id: K) -> PendingReply<K, A> {
        let (tx, rx) = oneshot::channel();
        self.table().insert(id, tx);
        PendingReply { pending: self.clone(), id, reply: rx }
    }

    fn table(&self) -> MutexGuard<'_, HashMap<K, oneshot::Sender<A>>> {
        // Insert and remove are single steps: a panic while the table was
        // held leaves it whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One registered request. However it ends — replied, the machine gone, or
/// its caller cancelled — dropping it takes it out of the table, so the
/// request of a cancelled caller leaves nothing behind.
struct PendingReply<K: Copy + Eq + Hash, A> {
    pending: PendingReplies<K, A>,
    id: K,
    reply: oneshot::Receiver<A>,
}

impl<K: Copy + Eq + Hash, A> Drop for PendingReply<K, A> {
    fn drop(&mut self) {
        self.pending.table().remove(&self.id);
    }
}

/// A running machine, for the callers that request of it.
pub struct Requester<S, E, K, A> {
    machine: Runtime<S, E>,
    pending: PendingReplies<K, A>,
    mint: fn(u64) -> K,
    sent: Arc<AtomicU64>,
}

impl<S, E, K, A> Clone for Requester<S, E, K, A> {
    fn clone(&self) -> Self {
        Requester { machine: self.machine.clone(), pending: self.pending.clone(), mint: self.mint, sent: Arc::clone(&self.sent) }
    }
}

impl<S, E, K, A> Requester<S, E, K, A>
where
    S: Send + Sync + 'static,
    E: Clone + PartialEq + Send + 'static,
    K: Copy + Eq + Hash,
{
    /// The requester of `machine`, whose handler completes `pending`. `mint`
    /// makes the feature's own correlation id from a count — a tuple
    /// struct's constructor is such a function — so the feature's domain
    /// names its id without naming this crate.
    pub fn new(machine: Runtime<S, E>, pending: PendingReplies<K, A>, mint: fn(u64) -> K) -> Self {
        Requester { machine, pending, mint, sent: Arc::new(AtomicU64::new(0)) }
    }

    pub fn machine(&self) -> &Runtime<S, E> {
        &self.machine
    }

    /// Send an event that needs no reply. False when it never reached the
    /// machine.
    pub fn send(&self, event: E) -> bool {
        self.machine.send(event)
    }

    /// Send the event `make` builds around a fresh id, and wait for its one
    /// reply — or for the machine to end.
    pub async fn request(&self, make: impl FnOnce(K) -> E) -> Response<A> {
        let id = (self.mint)(self.sent.fetch_add(1, Ordering::Relaxed) + 1);
        let mut pending = self.pending.register(id);
        let mut states = self.machine.state();
        if !self.machine.send(make(id)) {
            // The send itself says so: the event reached nobody.
            return Response::NotSent;
        }
        loop {
            tokio::select! {
                // A reply ready together with the end is still the reply.
                biased;
                got = &mut pending.reply => {
                    return got.map_or(Response::Unanswered, Response::Replied);
                }
                changed = states.changed() => {
                    if changed.is_err() {
                        return pending.reply.try_recv().map_or(Response::Unanswered, Response::Replied);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Effects, Events};
    use keepdeck_fsm::{stay, to, Next, Owed};
    use std::time::Duration;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    struct ProbeId(u64);

    /// A machine that replies to `Reply`, never replies to `Silent`, replies
    /// to `Echo` after a delay that falls as its number grows, and dies on
    /// `Die` — on its own task, as a panic in a machine does. Its state is
    /// the last id it heard.
    #[derive(Clone, Debug, PartialEq)]
    enum Probe {
        Reply(ProbeId),
        Silent(ProbeId),
        Echo(ProbeId, u8),
        ReplyThenDie(ProbeId),
        Die,
    }

    #[derive(Clone, Debug, PartialEq)]
    enum Said {
        Reply(ProbeId, u8),
        Later(ProbeId, u8),
        Die,
    }

    fn update(_: &Option<ProbeId>, event: Probe) -> Next<Option<ProbeId>, Said> {
        match event {
            Probe::Reply(id) => to(Some(id)).run(Said::Reply(id, 7)),
            Probe::Silent(id) => to(Some(id)),
            Probe::Echo(id, n) => to(Some(id)).run(Said::Later(id, n)),
            Probe::ReplyThenDie(id) => stay().run(Said::Reply(id, 7)).run(Said::Die),
            Probe::Die => stay().run(Said::Die),
        }
    }

    fn work(_: &Option<ProbeId>) -> Owed<Said, Probe> {
        Owed::nothing()
    }

    struct Handler(PendingReplies<ProbeId, u8>);

    impl Effects<Said, Probe> for Handler {
        fn run(&mut self, effect: Said, _: &Events<Probe>) {
            match effect {
                Said::Reply(id, n) => {
                    self.0.complete(id, n);
                }
                Said::Later(id, n) => {
                    let pending = self.0.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(u64::from(40 - n))).await;
                        pending.complete(id, n);
                    });
                }
                Said::Die => panic!("the machine dies"),
            }
        }
    }

    type ProbeRequester = Requester<Option<ProbeId>, Probe, ProbeId, u8>;

    fn probe() -> (ProbeRequester, PendingReplies<ProbeId, u8>) {
        let pending = PendingReplies::default();
        let machine = Runtime::start(None, update, work, Handler(pending.clone()));
        (Requester::new(machine, pending.clone(), ProbeId), pending)
    }

    async fn dead(requester: &ProbeRequester) {
        let mut states = requester.machine().state();
        requester.send(Probe::Die);
        while states.changed().await.is_ok() {}
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_caller_hears_the_machines_reply() {
        let (requester, _) = probe();
        assert_eq!(requester.request(Probe::Reply).await, Response::Replied(7));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_request_that_never_reached_the_machine_is_not_sent() {
        // The machine dies on a worker thread while this one watches its
        // states end: the window in which a mailbox could outlive them is a
        // few instructions wide, so it is met many times over.
        for _ in 0..2000 {
            let (requester, _) = probe();
            dead(&requester).await;
            assert!(!requester.send(Probe::Die), "the mailbox took an event after the machine was gone");
            assert_eq!(requester.request(Probe::Reply).await, Response::NotSent);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_machine_gone_after_the_send_without_replying_leaves_it_unanswered() {
        let (requester, _) = probe();
        let asking = {
            let requester = requester.clone();
            tokio::spawn(async move { requester.request(Probe::Silent).await })
        };
        requester.machine().state().wait_for(|at| at.value.is_some()).await.expect("the machine heard it");
        requester.send(Probe::Die);
        assert_eq!(asking.await.unwrap(), Response::Unanswered);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_reply_ready_together_with_the_end_is_still_the_reply() {
        let (requester, _) = probe();
        assert_eq!(requester.request(Probe::ReplyThenDie).await, Response::Replied(7));
    }

    /// Many requests at once, replied to out of order: each caller hears its own.
    #[tokio::test(start_paused = true)]
    async fn each_caller_hears_the_reply_to_its_own_request() {
        let (requester, _) = probe();
        let asked: Vec<_> = (0..32u8)
            .map(|n| {
                let requester = requester.clone();
                tokio::spawn(async move { (n, requester.request(|id| Probe::Echo(id, n)).await) })
            })
            .collect();
        for asking in asked {
            let (n, response) = asking.await.unwrap();
            assert_eq!(response, Response::Replied(n));
        }
    }

    /// A caller that stops waiting: the machine's reply finds nobody.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reply_to_a_caller_that_stopped_waiting_finds_nobody() {
        let (requester, pending) = probe();
        let asking = {
            let requester = requester.clone();
            tokio::spawn(async move { requester.request(Probe::Silent).await })
        };
        let id = requester.machine().state().wait_for(|at| at.value.is_some()).await.expect("heard").value.expect("an id");
        asking.abort();
        let _ = asking.await;
        assert!(!pending.complete(id, 7), "the reply found a caller that had stopped waiting");
    }
}
