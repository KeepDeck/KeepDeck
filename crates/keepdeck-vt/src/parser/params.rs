//! A sequence's parameters with their sub-parameters, as xterm keeps them
//! (`common/parser/Params.ts`): at most 32 of each, every value clamped to
//! `0x7FFFFFFF`, an empty sub-parameter stored as -1.

const MAX_PARAMS: usize = 32;
const MAX_SUB_PARAMS: usize = 32;
const MAX_VALUE: i32 = 0x7FFF_FFFF;

#[derive(Debug)]
pub(crate) struct Params {
    params: [i32; MAX_PARAMS],
    len: usize,
    sub_params: [i32; MAX_SUB_PARAMS],
    sub_len: usize,
    /// Each parameter's sub-parameters: `start << 8 | end` in `sub_params`.
    sub_index: [u16; MAX_PARAMS],
    reject_digits: bool,
    reject_sub_digits: bool,
    digit_is_sub: bool,
}

impl Params {
    /// No parameters: what `reset` leaves before the parser adds the first.
    pub(crate) fn new() -> Self {
        Self {
            params: [0; MAX_PARAMS],
            len: 0,
            sub_params: [0; MAX_SUB_PARAMS],
            sub_len: 0,
            sub_index: [0; MAX_PARAMS],
            reject_digits: false,
            reject_sub_digits: false,
            digit_is_sub: false,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.len = 0;
        self.sub_len = 0;
        self.reject_digits = false;
        self.reject_sub_digits = false;
        self.digit_is_sub = false;
    }

    pub(crate) fn add_param(&mut self, value: i32) {
        self.digit_is_sub = false;
        if self.len >= MAX_PARAMS {
            self.reject_digits = true;
            return;
        }
        let at = self.sub_len as u16;
        self.sub_index[self.len] = at << 8 | at;
        self.params[self.len] = value;
        self.len += 1;
    }

    pub(crate) fn add_sub_param(&mut self, value: i32) {
        self.digit_is_sub = true;
        if self.len == 0 {
            return;
        }
        if self.reject_digits || self.sub_len >= MAX_SUB_PARAMS {
            self.reject_sub_digits = true;
            return;
        }
        self.sub_params[self.sub_len] = value;
        self.sub_len += 1;
        self.sub_index[self.len - 1] += 1;
    }

    pub(crate) fn add_digit(&mut self, digit: i32) {
        let len = if self.digit_is_sub {
            self.sub_len
        } else {
            self.len
        };
        if self.reject_digits || len == 0 || (self.digit_is_sub && self.reject_sub_digits) {
            return;
        }
        let store = if self.digit_is_sub {
            &mut self.sub_params
        } else {
            &mut self.params
        };
        let current = store[len - 1];
        store[len - 1] = if current == -1 {
            digit
        } else {
            (i64::from(current) * 10 + i64::from(digit)).min(i64::from(MAX_VALUE)) as i32
        };
    }

    /// How many parameters the sequence has (at least 1 after a CSI or DCS
    /// starts: an empty sequence has one, 0).
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Parameter `index`, or 0 past the last.
    pub(crate) fn get(&self, index: usize) -> i32 {
        if index < self.len {
            self.params[index]
        } else {
            0
        }
    }

    /// The sub-parameters of parameter `index` (empty when it has none).
    pub(crate) fn sub(&self, index: usize) -> &[i32] {
        if index >= self.len {
            return &[];
        }
        let at = self.sub_index[index];
        &self.sub_params[usize::from(at >> 8)..usize::from(at & 0xFF)]
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = i32> + '_ {
        self.params[..self.len].iter().copied()
    }
}
