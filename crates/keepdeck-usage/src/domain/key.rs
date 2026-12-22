//! How a call and a running total are remembered: by 16 bytes of their own
//! id. The bytes are what stores already hold, so they never change.

use std::fmt;

/// What a call or a running total is remembered by.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key([u8; 16]);

impl Key {
    /// A call's: the agents' ids are unique within an agent, not across
    /// agents.
    pub fn of_call(agent: &str, id: &str) -> Key {
        let mut first: u64 = 0xcbf2_9ce4_8422_2325;
        let mut second: u64 = 0x9e37_79b9_7f4a_7c15;
        for byte in agent.bytes().chain([0]).chain(id.bytes()) {
            first = (first ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            second = (second ^ u64::from(byte)).wrapping_mul(0xff51_afd7_ed55_8ccd);
            second ^= second >> 29;
        }
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&first.to_be_bytes());
        bytes[8..].copy_from_slice(&second.to_be_bytes());
        Key(bytes)
    }

    /// A running total's: one count of one session.
    pub fn of_total(agent: &str, session: &str, id: &str) -> Key {
        Key::of_call(agent, &format!("tally\u{0}{session}\u{0}{id}"))
    }

    pub fn bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl From<[u8; 16]> for Key {
    fn from(bytes: [u8; 16]) -> Key {
        Key(bytes)
    }
}

/// As hexadecimal digits: how an event's id spells it.
impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({self})")
    }
}
