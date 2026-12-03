//! Last known word of every telegram, per bus device.

use std::collections::HashMap;

#[derive(Debug, Default, Clone)]
pub struct TelegramCache {
    words: HashMap<(u8, u16), u16>,
}

impl TelegramCache {
    /// Stores a received word (`None`: the gateway has no value). Returns whether it changed.
    pub fn update(&mut self, bus_address: u8, infonumber: u16, word: Option<u16>) -> bool {
        let key = (bus_address, infonumber);
        match word {
            Some(w) => self.words.insert(key, w) != Some(w),
            None => self.words.remove(&key).is_some(),
        }
    }

    /// Big-endian bytes of the telegrams in the given order, once all are known.
    pub fn bytes(&self, bus_address: u8, telegrams: &[u16]) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(telegrams.len() * 2);
        for &t in telegrams {
            out.extend(self.words.get(&(bus_address, t))?.to_be_bytes());
        }
        Some(out)
    }

    pub fn clear(&mut self) {
        self.words.clear();
    }
}
