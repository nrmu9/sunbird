//! Discord's own menu on a person, opened from a plugin's page the way a
//! member list row opens it ([`phoenix_sigs::locate::user_menu`]).

use std::{
   ffi::c_void,
   mem::ManuallyDrop,
   ptr,
   sync::OnceLock,
};

use crate::gpui::SharedString;

/// The app, the entity, its type name for lease panics, and the closure.
type UpdateFn =
   unsafe extern "C" fn(*mut c_void, *const usize, *const u8, usize, *mut c_void, *const c_void);

static OPENER: OnceLock<(UpdateFn, usize)> = OnceLock::new();

/// Rust's `Option` of an id.
#[repr(C)]
struct MaybeId {
   some: u64,
   id:   u64,
}

impl From<Option<u64>> for MaybeId {
   fn from(id: Option<u64>) -> Self {
      Self {
         some: id.is_some().into(),
         id:   id.unwrap_or_default(),
      }
   }
}

/// What Discord's closure takes out of the frame that asks for the menu.
#[repr(C)]
struct Request {
   id:      ManuallyDrop<SharedString>,
   at:      *const [f32; 2],
   channel: *const MaybeId,
   user:    *const u64,
   server:  *const MaybeId,
}

/// Discord's closure: the request, the workspace, and whether it ran.
#[repr(C)]
struct Opener {
   request:   *mut Request,
   workspace: *const usize,
   ran:       *mut bool,
}

pub fn install(ix: &crate::located::LazyIndex<'_>) {
   match crate::located::USER_MENU.get(ix) {
      Ok(found) => {
         // SAFETY: the located function, whose six pointer-sized arguments
         // `UpdateFn` spells.
         let update = unsafe { std::mem::transmute::<usize, UpdateFn>(found.update) };
         let _ = OPENER.set((update, found.opener));
      },
      Err(err) => log::warn!("user menu: {err}"),
   }
}

pub fn ready() -> bool {
   OPENER.get().is_some()
}

/// Opens the menu on `user` at `at`, as a member of `server` when set.
///
/// # Safety
///
/// `app` is the live App on the UI thread, with the workspace not leased.
pub unsafe fn open(app: *mut c_void, at: (f32, f32), user: u64, server: Option<u64>) {
   const WORKSPACE: &str = "Workspace";
   let Some(&(update, vtable)) = OPENER.get() else {
      return;
   };
   // SAFETY: the caller's App.
   let Some(context) = (unsafe { crate::read_state::workspace(app) }) else {
      return;
   };
   let (at, channel, server) = (<[f32; 2]>::from(at), None.into(), server.into());
   let mut request = Request {
      id:      ManuallyDrop::new(SharedString::from_static("sunbird-user-menu")),
      at:      &raw const at,
      channel: &raw const channel,
      user:    &raw const user,
      server:  &raw const server,
   };
   let mut ran = false;
   let mut opener = Opener {
      request:   &raw mut request,
      workspace: &raw const context[1],
      ran:       &raw mut ran,
   };
   // SAFETY: the closure is Discord's own and runs before this returns, with
   // the captures its vtable was located for. It takes the request's id, whose
   // text is static, and copies the rest. The workspace is live, and its weak
   // handle holds what a strong one does.
   unsafe {
      update(
         app,
         &raw const context[1],
         WORKSPACE.as_ptr(),
         WORKSPACE.len(),
         (&raw mut opener).cast(),
         ptr::with_exposed_provenance(vtable),
      );
   }
}
