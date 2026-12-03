//! Last known word of every telegram, per bus device and service number.

use std::collections::HashMap;

/// Where a telegram comes from: bus address, service number (`snr`) if any.
pub type Source = (u8, Option<u16>);

#[derive(Debug, Default, Clone)]
pub struct TelegramCache {
    words: HashMap<(Source, u16), u16>,
}

impl TelegramCache {
    /// Stores a received word (`None`: the gateway has no value). Returns whether it changed.
    pub fn update(&mut self, source: Source, infonumber: u16, word: Option<u16>) -> bool {
        let key = (source, infonumber);
        match word {
            Some(w) => self.words.insert(key, w) != Some(w),
            None => self.words.remove(&key).is_some(),
        }
    }

    /// Big-endian bytes of the telegrams in the given order, once all are known.
    pub fn bytes(&self, source: Source, telegrams: &[u16]) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(telegrams.len() * 2);
        for &t in telegrams {
            out.extend(self.words.get(&(source, t))?.to_be_bytes());
        }
        Some(out)
    }

    pub fn clear(&mut self) {
        self.words.clear();
    }
}
