//! Phase 4.1a observation only. Capacity/payload accounting, not an allocator or VRAM profiler.
//! Hash tables count capacity * entry size; B-trees count live entry payload only. Allocator,
//! bucket/control/node slack, Arc headers, channels, stacks and graphics-driver overhead are excluded.
use std::{collections::{BTreeMap, HashMap, HashSet, VecDeque}, mem::size_of, sync::Arc};

#[derive(Default)]
pub(crate) struct Memory {
    pub(crate) bytes: BTreeMap<&'static str, usize>,
    pub(crate) counts: BTreeMap<&'static str, usize>,
    seen: HashSet<usize>,
}
impl Memory {
    pub(crate) fn add(&mut self, part: &'static str, bytes: usize) { *self.bytes.entry(part).or_default() += bytes; }
    pub(crate) fn count(&mut self, part: &'static str, n: usize) { *self.counts.entry(part).or_default() += n; }
    pub(crate) fn once<T: ?Sized>(&mut self, value: &Arc<T>) -> bool { self.seen.insert(Arc::as_ptr(value) as *const () as usize) }
    pub(crate) fn vec<T>(&mut self, part: &'static str, value: &Vec<T>) { self.add(part, value.capacity() * size_of::<T>()); }
    pub(crate) fn deque<T>(&mut self, part: &'static str, value: &VecDeque<T>) { self.add(part, value.capacity() * size_of::<T>()); }
    pub(crate) fn map<K,V>(&mut self, part: &'static str, value: &HashMap<K,V>) { self.add(part, value.capacity() * size_of::<(K,V)>()); }
    pub(crate) fn set<K>(&mut self, part: &'static str, value: &HashSet<K>) { self.add(part, value.capacity() * size_of::<K>()); }
    pub(crate) fn tree<K,V>(&mut self, part: &'static str, value: &BTreeMap<K,V>) { self.add(part, value.len() * size_of::<(K,V)>()); }
    pub(crate) fn near(&mut self, part: &'static str, n: &crate::head_service::NearFacts) {
        if let Some(s) = &n.software { self.add(part, s.capacity()); }
        self.vec(part, &n.embedded);
    }
    pub(crate) fn print(&self, case: usize, when: &str) {
        for (part, bytes) in &self.bytes { println!("MEASURE41A memory photos={case} when={when} part={part} bytes={bytes}"); }
        for (part, count) in &self.counts { println!("MEASURE41A count photos={case} when={when} part={part} count={count}"); }
    }
}
