//! People in the dialogs of who reacted to a message and who voted in a poll,
//! whose rows make their names the same way.

use std::{
   ffi::c_void,
   sync::OnceLock,
};

use phoenix_hook::image::Image;
use phoenix_runtime::RoleColorPlace;
use phoenix_sigs::{
   Found,
   locate::role_colors::{
      self,
      DialogName,
   },
};

type Line = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type TextColor = unsafe extern "C" fn(*mut c_void, u32) -> *mut c_void;

struct Hook {
   found: DialogName,
   line:  Line,
   color: TextColor,
}

pub struct Dialog {
   place: RoleColorPlace,
   hook:  OnceLock<Hook>,
}

pub static REACTORS: Dialog = Dialog::new(RoleColorPlace::Reactors);
pub static VOTERS: Dialog = Dialog::new(RoleColorPlace::PollVoters);

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let color = match crate::located::HEADER_TEXT.get(ix) {
      Ok(text) => text.color,
      Err(err) => {
         log::warn!("role colors: {err}, reactors and voters keep their color");
         return;
      },
   };
   // Both read the reactor's row, so both come before either is hooked.
   let reactor = crate::located::get("role_colors::reactor_name", || {
      role_colors::reactor_name(ix)
   });
   let voter = crate::located::get("role_colors::voter_name", || role_colors::voter_name(ix));
   REACTORS.install(image, reactor, color, reactor_detour as *const () as usize);
   VOTERS.install(image, voter, color, voter_detour as *const () as usize);
}

impl Dialog {
   const fn new(place: RoleColorPlace) -> Self {
      Self {
         place,
         hook: OnceLock::new(),
      }
   }

   pub fn ready(&self) -> bool {
      self.hook.get().is_some()
   }

   fn install(
      &self,
      image: &Image<'static>,
      found: Found<DialogName>,
      color: usize,
      detour: usize,
   ) {
      let found = match found {
         Ok(found) => found,
         Err(err) => {
            log::warn!("role colors: {err}, {:?} keep their color", self.place);
            return;
         },
      };
      let abi = phoenix_hook::x86::Abi::of(image);
      let island = [
         found.person.island(abi.arg(1)),
         found.dialog.island(abi.arg(2)),
      ]
      .concat();
      // SAFETY: runs before Discord's threads; the island only sets argument
      // registers the one-argument call does not read.
      match unsafe { image.hook_call(found.site, &island, detour) } {
         Ok(line) => {
            // SAFETY: the call's own target, and the setter the header's node
            // text is colored with, which takes the same nodes.
            let hook = unsafe {
               Hook {
                  found,
                  line: std::mem::transmute::<usize, Line>(line),
                  color: std::mem::transmute::<usize, TextColor>(color),
               }
            };
            let _ = self.hook.set(hook);
            log::info!("role colors: hooked {:?} @ {:#x}", self.place, found.site);
         },
         Err(err) => log::warn!("role colors: {:?} hook failed: {err}", self.place),
      }
   }

   /// # Safety
   ///
   /// The arguments are the hooked call's, with what its island adds.
   unsafe fn name(&self, node: *mut c_void, person: *const u8, dialog: *const u8) -> *mut c_void {
      let hook = self.hook.wait();
      // SAFETY: the call's own argument, then fields the locator decoded from
      // the row's reads of the same person and dialog.
      unsafe {
         let node = (hook.line)(node);
         if super::shows(self.place)
            && let [some, guild] = dialog
               .offset(hook.found.guild)
               .cast::<[u64; 2]>()
               .read_unaligned()
            && some == 1
            && let user = person
               .offset(hook.found.user)
               .cast::<u64>()
               .read_unaligned()
            && let Some(color) = super::member_color(guild, user)
         {
            return (hook.color)(node, super::opaque(color));
         }
         node
      }
   }
}

unsafe extern "C" fn reactor_detour(
   node: *mut c_void,
   person: *const u8,
   dialog: *const u8,
) -> *mut c_void {
   // SAFETY: forwarded.
   unsafe { REACTORS.name(node, person, dialog) }
}

unsafe extern "C" fn voter_detour(
   node: *mut c_void,
   person: *const u8,
   dialog: *const u8,
) -> *mut c_void {
   // SAFETY: forwarded.
   unsafe { VOTERS.name(node, person, dialog) }
}
