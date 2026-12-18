//! Role colors where Discord draws a member's name without one, for the
//! `role-color-*` tweaks. Each place has its own hook and can be missing from
//! a build alone.

use std::{
   cell::RefCell,
   ffi::c_void,
   sync::{
      OnceLock,
      atomic::{
         AtomicU8,
         AtomicUsize,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phoenix_hook::image::Image;
use phoenix_runtime::{
   RoleColorPlace,
   markup::Server,
};
use phoenix_sigs::locate::role_colors::{
   self,
   MemberColor,
   RoleById,
};

use crate::{
   cache::BoundedCache,
   redraw,
};

mod composer;
mod dialogs;
mod member_list;
mod mentions;
pub mod messages;
mod voice;

static MEMBER: OnceLock<MemberColor> = OnceLock::new();
/// The places a plugin holds, a bit per [`RoleColorPlace`].
static SHOWN: AtomicU8 = AtomicU8::new(0);

/// More than a channel's rows on screen, so a redraw looks no server up again.
const MAX_MESSAGES: usize = 512;

thread_local! {
   static ROWS: RefCell<BoundedCache<Row>> = RefCell::new(BoundedCache::new(MAX_MESSAGES));
}

/// Where a message was posted and by whom.
#[derive(Clone, Copy)]
struct Row {
   guild:  Option<u64>,
   author: Option<u64>,
   /// When to look for the server again, which is not stored yet.
   again:  Option<Instant>,
}

/// Phoenix stores a new channel within a few seconds.
const AGAIN: Duration = Duration::from_secs(3);

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   match crate::located::get("role_colors::member_color", || {
      role_colors::member_color(ix)
   }) {
      Ok(found) => {
         let _ = MEMBER.set(found);
      },
      Err(err) => {
         log::warn!("role colors: {err}");
         return;
      },
   }
   mentions::install(image, ix);
   composer::install(image, ix);
   member_list::install(image, ix);
   voice::install(image, ix);
   dialogs::install(image, ix);
}

pub fn ready(place: RoleColorPlace) -> bool {
   match place {
      RoleColorPlace::Mentions => mentions::ready(),
      RoleColorPlace::ComposerMentions => composer::ready(),
      RoleColorPlace::MemberList => member_list::ready(),
      RoleColorPlace::VoiceUsers => voice::ready(),
      RoleColorPlace::Reactors => dialogs::REACTORS.ready(),
      RoleColorPlace::PollVoters => dialogs::VOTERS.ready(),
   }
}

/// Colors exactly `places`, and draws what changed again.
pub fn show(places: impl Iterator<Item = RoleColorPlace>) {
   let shown = places.fold(0, |shown, place| shown | bit(place));
   let changed = SHOWN.swap(shown, Ordering::AcqRel) ^ shown;
   if changed & bit(RoleColorPlace::MemberList) != 0 {
      // The list keeps its headers through a redraw request.
      crate::mana_theme::repaint();
   }
   if changed != 0 {
      crate::accessories::invalidate_discord_windows();
   }
}

const fn bit(place: RoleColorPlace) -> u8 {
   1 << place as u8
}

fn shows(place: RoleColorPlace) -> bool {
   SHOWN.load(Ordering::Acquire) & bit(place) != 0
}

/// Whether rows have to report the messages they draw.
pub fn reads_rows() -> bool {
   shows(RoleColorPlace::Mentions) || messages::active()
}

/// The server of the message row rendering on this thread.
fn rendering_server() -> Option<u64> {
   row(crate::accessories::current_rendering_message_id())?.guild
}

/// What the row that drew `message` last says of it.
fn row(message: u64) -> Option<Row> {
   #[derive(serde::Deserialize)]
   struct Posted {
      author: Option<Author>,
   }
   #[derive(serde::Deserialize)]
   struct Author {
      id: String,
   }
   if message == 0 {
      return None;
   }
   let known = ROWS.with_borrow(|rows| rows.get(message).copied());
   if let Some(known) = known
      && known.again.is_none_or(|at| Instant::now() < at)
   {
      return Some(known);
   }
   let json = crate::rows::json(message)?;
   let server = crate::markup::live_server(message)?;
   let row = Row {
      guild:  match server {
         Server::In(guild) => Some(guild),
         Server::Direct | Server::Unknown => None,
      },
      again:  (server == Server::Unknown).then(|| Instant::now() + AGAIN),
      author: serde_json::from_str::<Posted>(&json)
         .ok()
         .and_then(|posted| posted.author?.id.parse().ok()),
   };
   ROWS.with_borrow_mut(|rows| rows.insert(message, row));
   Some(row)
}

/// `0xRRGGBB` of `user`'s highest colored role in `guild`, from Discord's
/// store. `None` off the UI thread.
fn member_color(guild: u64, user: u64) -> Option<u32> {
   // SAFETY: the getter the locator found, with the store it reads.
   with_store(|found, store| unsafe { color_of(found.color, store, guild, user) })
      .filter(|&color| color != 0)
}

/// `0xRRGGBB` of `role` in `guild`, as [`member_color`].
fn role_color(lookup: &RoleById, guild: u64, role: u64) -> Option<u32> {
   type Lookup = unsafe extern "C" fn(*mut usize, *const c_void, u64, u64, u64) -> *mut usize;
   const SOME: u64 = 1;
   with_store(|_, store| {
      let mut out = [0_usize; 8];
      // SAFETY: the locator decoded the arguments and the color's place, and
      // what comes back is an `Arc<str>` and that color. The store holds the
      // name too while it is borrowed, so giving this count back frees nothing.
      unsafe {
         std::mem::transmute::<usize, Lookup>(lookup.func)(
            out.as_mut_ptr(),
            store,
            SOME,
            guild,
            role,
         );
         if out[0] == 0 {
            return None;
         }
         AtomicUsize::from_ptr(std::ptr::with_exposed_provenance_mut(out[0]))
            .fetch_sub(1, Ordering::Release);
         Some(out.as_ptr().byte_offset(lookup.color).cast::<u32>().read())
      }
   })
   .filter(|&color| color != 0)
}

/// Discord's `0xRRGGBBAA` of a role's color.
const fn opaque(color: u32) -> u32 {
   color << 8 | 0xFF
}

/// Runs `read` on Discord's store, borrowed. `None` off the UI thread.
fn with_store<T>(read: impl FnOnce(&MemberColor, *const c_void) -> Option<T>) -> Option<T> {
   let found = MEMBER.get()?;
   let app = redraw::current_app()?;
   // Only the views an account's window is made of know their client, and the
   // ones in them do not.
   let client = redraw::nearest_view(|entity| {
      // SAFETY: the locator decoded the context's fields, with the live App on
      // its own thread.
      let client =
         unsafe { std::mem::transmute::<usize, ClientFn>(found.client)(&Context { app, entity }) };
      (!client.is_null()).then_some(client)
   })?;
   // SAFETY: `Store` reads the handle as Discord's message header does.
   let store = unsafe { Store::read(found, client.byte_offset(found.handle)) };
   read(found, store.get())
}

/// GPUI's `Context`, as far as the client lookup reads it.
#[repr(C)]
struct Context {
   app:    *mut c_void,
   entity: redraw::EntityId,
}

type ClientFn = unsafe extern "C" fn(&Context) -> *mut c_void;

/// Discord's read guard of its store.
struct Store {
   found: &'static MemberColor,
   /// Discord's guard, which is three words and an `Instant`.
   guard: [usize; 16],
}

impl Store {
   /// # Safety
   ///
   /// `handle` is the live client's, on the UI thread.
   unsafe fn read(found: &'static MemberColor, handle: *mut c_void) -> Self {
      type Read =
         unsafe extern "C" fn(*mut usize, *mut c_void, &'static std::panic::Location<'static>);
      let mut guard = [0; 16];
      // SAFETY: the locator checked this is the borrow the header makes, with
      // these arguments. It is recursive, so an outer read does not block it.
      unsafe {
         std::mem::transmute::<usize, Read>(found.read)(
            guard.as_mut_ptr(),
            handle,
            std::panic::Location::caller(),
         );
      }
      Self { found, guard }
   }

   const fn get(&self) -> *const c_void {
      std::ptr::with_exposed_provenance::<c_void>(self.guard[0])
         .wrapping_byte_offset(self.found.store)
   }
}

impl Drop for Store {
   fn drop(&mut self) {
      // SAFETY: the guard `read` filled, released once by its own drop.
      unsafe {
         std::mem::transmute::<usize, unsafe extern "C" fn(*mut usize)>(self.found.release)(
            self.guard.as_mut_ptr(),
         );
      }
   }
}

/// Calls the getter at `getter`, whose `Option<u32>` comes back in two
/// registers, which no C return type does on Windows.
///
/// # Safety
///
/// `getter` is the located member color getter and `store` is held.
unsafe fn color_of(getter: usize, store: *const c_void, guild: u64, user: u64) -> Option<u32> {
   let (some, color): (u32, u64);
   // SAFETY: the callee keeps the platform's C convention for its arguments
   // and saved registers, with 32 bytes of shadow space on Windows.
   #[cfg(windows)]
   unsafe {
      std::arch::asm!(
         "sub rsp, 32",
         "call {getter}",
         "add rsp, 32",
         getter = in(reg) getter,
         in("rcx") store,
         inlateout("rdx") guild => color,
         in("r8") user,
         lateout("eax") some,
         clobber_abi("C"),
      );
   }
   // SAFETY: as above.
   #[cfg(not(windows))]
   unsafe {
      std::arch::asm!(
         "call {getter}",
         getter = in(reg) getter,
         in("rdi") store,
         in("rsi") guild,
         inlateout("rdx") user => color,
         lateout("eax") some,
         clobber_abi("C"),
      );
   }
   #[expect(clippy::cast_possible_truncation, reason = "the color is edx")]
   (some & 1 == 1).then_some(color as u32)
}
