//! Deleting messages without Discord's confirmation, for the
//! `no-delete-confirm` tweak: its own Delete runs as if Shift were held
//! ([`phoenix_sigs::locate::chat::delete_command`]).

use std::sync::{
   OnceLock,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

use phoenix_hook::image::Image;

/// `run(pane, command, message id, skip, window, app)`.
type RunFn = unsafe extern "C" fn(usize, u8, u64, bool, usize, usize);

/// The command runner, with the number Delete has there.
static RUN: OnceLock<(RunFn, u8)> = OnceLock::new();
static SKIP: AtomicBool = AtomicBool::new(false);

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::DELETE_COMMAND.get(ix) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("delete confirm: {err}, deleting always asks");
         return;
      },
   };
   // SAFETY: runs before Discord's threads; the detour has the runner's ABI
   // and forwards every argument.
   if let Some(run) = unsafe {
      crate::hook::<RunFn>(
         image,
         found.run,
         run_detour as *const () as usize,
         "delete confirm: hook failed",
      )
   } {
      let _ = RUN.set((run, found.command));
   }
}

pub fn ready() -> bool {
   RUN.get().is_some()
}

pub fn skip(on: bool) {
   SKIP.store(on, Ordering::Relaxed);
}

unsafe extern "C" fn run_detour(
   pane: usize,
   command: u8,
   message: u64,
   skip: bool,
   window: usize,
   app: usize,
) {
   let (run, delete) = RUN.wait();
   let skip = skip || command == *delete && SKIP.load(Ordering::Relaxed);
   // SAFETY: forwards the runner's own arguments, `skip` as Shift sets it.
   unsafe { run(pane, command, message, skip, window, app) };
}
