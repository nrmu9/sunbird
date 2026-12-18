//! User mentions in the message box, drawn the way Discord draws a role's
//! there: in its color on a fainter one of it.

use std::{
   cell::Cell,
   ffi::c_void,
   sync::OnceLock,
};

use phoenix_hook::{
   image::Image,
   x86::Regs,
};
use phoenix_runtime::RoleColorPlace;
use phoenix_sigs::locate::role_colors;

/// Discord's `Option` of a color: a tag and four floats.
type RoleColor = [u32; 5];
type Colors = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
type Style = unsafe extern "C" fn(*mut c_void, *const RoleColor, bool, *mut c_void) -> *mut c_void;
type Convert = unsafe extern "C" fn(*mut RoleColor, u32, u32, *mut c_void) -> *mut RoleColor;

struct Hook {
   style:   Style,
   convert: Convert,
   _pill:   phoenix_hook::Observed,
}

static HOOK: OnceLock<Hook> = OnceLock::new();
/// What the two calls went to, at rest and under the pointer. One stays hooked
/// when the other fails.
static PLAIN: [OnceLock<Colors>; 2] = [const { OnceLock::new() }; 2];

thread_local! {
   /// The color of the user whose pill is being built.
   static USER: Cell<Option<u32>> = const { Cell::new(None) };
}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("role_colors::composer_mention", || {
      role_colors::composer_mention(ix)
   }) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("role colors: {err}, mentions in the message box keep their color");
         return;
      },
   };
   // SAFETY: the locator found the pill's entry, whose call the observer
   // leaves as it is.
   let pill = match unsafe { phoenix_hook::x86::observe(image, found.pill, entered, 0) } {
      Ok(pill) => pill,
      Err(err) => {
         log::warn!("role colors: message box mention hook failed: {err}");
         return;
      },
   };
   let hooked = [rest_detour as Colors, hovered_detour]
      .into_iter()
      .zip(found.colors)
      .zip(&PLAIN)
      .all(|((detour, site), plain)| {
         // SAFETY: runs before Discord's threads; the detour has the ABI of
         // both calls.
         let original = unsafe {
            crate::hook_call::<Colors>(
               image,
               site,
               detour as *const () as usize,
               "role colors: message box mentions",
            )
         };
         original.is_some_and(|original| plain.set(original).is_ok())
      });
   if hooked {
      // SAFETY: the locator decoded what Discord's role pills pass to both.
      let (style, convert) = unsafe {
         (
            std::mem::transmute::<usize, Style>(found.style),
            std::mem::transmute::<usize, Convert>(found.color),
         )
      };
      let _ = HOOK.set(Hook {
         style,
         convert,
         _pill: pill,
      });
      log::info!(
         "role colors: hooked message box mentions @ {:#x}",
         found.pill
      );
   }
}

pub fn ready() -> bool {
   HOOK.get().is_some()
}

extern "C" fn entered(_: usize, regs: &Regs) {
   let color = super::shows(RoleColorPlace::ComposerMentions).then(|| {
      // SAFETY: the pill takes a user and an `Option<u64>` of a server after
      // its return slot.
      let [user, some, guild] =
         unsafe { [1, 2, 3].map(|slot| crate::members::entry_arg(regs, slot)) };
      (some == 1)
         .then(|| super::member_color(guild, user))
         .flatten()
   });
   USER.set(color.flatten());
}

unsafe extern "C" fn rest_detour(out: *mut c_void, cx: *mut c_void) -> *mut c_void {
   // SAFETY: the call's own arguments.
   unsafe { colors(0, out, cx) }
}

unsafe extern "C" fn hovered_detour(out: *mut c_void, cx: *mut c_void) -> *mut c_void {
   // SAFETY: the call's own arguments.
   unsafe { colors(1, out, cx) }
}

unsafe fn colors(state: usize, out: *mut c_void, cx: *mut c_void) -> *mut c_void {
   const SOME: u32 = 1;
   let (Some(hook), Some(rgb)) = (HOOK.get(), USER.get()) else {
      // SAFETY: the call's own arguments.
      return unsafe { (PLAIN[state].wait())(out, cx) };
   };
   let mut color = RoleColor::default();
   // SAFETY: what Discord's role pills do with a role's color, with the same
   // `out` and context. A setting that hides role colors leaves no color,
   // which Discord styles as a plain pill.
   unsafe {
      (hook.convert)(&raw mut color, SOME, rgb, cx);
      (hook.style)(out, &raw const color, state == 1, cx)
   }
}
