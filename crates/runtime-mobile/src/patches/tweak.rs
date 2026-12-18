//! Tweaks several plugins may hold at once.

use std::sync::{
   Mutex,
   PoisonError,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

use crate::{
   bridge,
   patches::ACTIVE,
};

/// The handles plugins hold on one tweak.
pub struct Holds {
   on:      AtomicBool,
   handles: Mutex<Vec<u64>>,
}

impl Holds {
   pub const fn new() -> Self {
      Self {
         on:      AtomicBool::new(false),
         handles: Mutex::new(Vec::new()),
      }
   }

   pub fn take(&self) -> u64 {
      let handle = bridge::next_handle();
      self
         .handles
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .push(handle);
      self.on.store(true, Ordering::Release);
      ACTIVE.store(true, Ordering::Release);
      handle
   }

   /// Releases `handle`, false when it is not a hold of this tweak.
   pub fn release(&self, handle: u64) -> bool {
      let mut handles = self.handles.lock().unwrap_or_else(PoisonError::into_inner);
      let Some(at) = handles.iter().position(|held| *held == handle) else {
         return false;
      };
      handles.swap_remove(at);
      self.on.store(!handles.is_empty(), Ordering::Release);
      true
   }

   pub fn any(&self) -> bool {
      self.on.load(Ordering::Acquire)
   }
}
