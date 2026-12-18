//! Mentions of users Discord has not loaded: written as `<@id>` in place of
//! "@unknown-user", and heard as the pointer enters one.
//!
//! Every rich text in Discord writes one the same way, so the two functions it
//! calls for that are hooked ([`locate`]): the one that makes the placeholder,
//! and the push of the link it goes into, which has the user's id. The text
//! is drawn by itself wherever it is, so its layout finds it, and the `Div`
//! laid out around it hears the pointer.

use std::{
   cell::Cell,
   collections::HashSet,
   ffi::c_void,
   sync::{
      LazyLock,
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_runtime::UiRefusal;
use phoenix_sigs::locate::{
   scroll::{
      self,
      MouseMove,
   },
   unknown_mention as locate,
};

use crate::gpui::{
   self,
   RcFnVtbl,
};

/// `(&mut String, kind) -> &mut String`, the string's slot both ways.
type PlaceholderFn = unsafe extern "C" fn(*mut c_void, u8) -> *mut c_void;
/// `(&mut builder, text, len, &style, &link)`.
type PushFn =
   unsafe extern "C" fn(*mut c_void, *const u8, usize, *const c_void, *const u8) -> *mut c_void;

/// `(&mut text, id, inspector id, window, app) -> LayoutId`.
type LayOutFn = unsafe extern "C" fn(usize, usize, usize, usize, usize) -> usize;

struct Hooked {
   /// The `kind` of a user's placeholder.
   kind:  u8,
   /// Where a link keeps the user's id.
   user:  usize,
   /// `size_of::<StyledText>()`.
   text:  usize,
   moves: MouseMove,
}

/// Set once all three hooks are in. One that went in stays when another fails,
/// so each keeps its original on its own.
static HOOKED: OnceLock<Hooked> = OnceLock::new();
static PLACEHOLDER: OnceLock<PlaceholderFn> = OnceLock::new();
static PUSH: OnceLock<PushFn> = OnceLock::new();
static LAY_OUT: OnceLock<LayOutFn> = OnceLock::new();
static HOVERS: AtomicBool = AtomicBool::new(false);
/// Whether the hovers went on since the last mouse move.
static AGAIN: AtomicBool = AtomicBool::new(false);

/// Everyone written as `<@id>` since the hovers went on, so a message that
/// only says `<@id>` is not taken for a mention.
static WRITTEN: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(Mutex::default);

thread_local! {
   /// The last placeholder made was a user's, and no link was pushed since.
   static UNLOADED: Cell<bool> = const { Cell::new(false) };
   /// The innermost `Div` being laid out.
   static INSIDE: Cell<*mut u8> = const { Cell::new(std::ptr::null_mut()) };
   /// The user the pointer is on, 0 for none, as far as this mouse move got.
   static UNDER: Cell<u64> = const { Cell::new(0) };
   /// The user the pointer was last told to be on.
   static TOLD: Cell<u64> = const { Cell::new(0) };
   /// The last phase a mouse move was heard in.
   static PHASE: Cell<u8> = const { Cell::new(crate::modal::PHASE_BUBBLE) };
}

pub fn hovering() -> bool {
   HOVERS.load(Ordering::Acquire)
}

pub fn set_hovers(on: bool) -> Result<(), UiRefusal> {
   if on && (HOOKED.get().is_none() || !crate::elements::supported()) {
      return Err(if cfg!(x86_desktop) {
         UiRefusal::NotFoundInThisBuild
      } else {
         UiRefusal::NotOnThisPlatform
      });
   }
   HOVERS.store(on, Ordering::Release);
   AGAIN.store(on, Ordering::Release);
   if !on {
      written().clear();
   }
   crate::mana_theme::request_apply();
   Ok(())
}

fn written() -> std::sync::MutexGuard<'static, HashSet<u64>> {
   WRITTEN.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = crate::located::get("unknown_mention::unknown_mention", || {
      locate::unknown_mention(ix)
   });
   let moves = crate::located::get("scroll::mouse_move", || scroll::mouse_move(ix));
   let text = crate::located::get("unknown_mention::styled_text", || locate::styled_text(ix));
   let (found, moves, text) = match (found, moves, text) {
      (Ok(found), Ok(moves), Ok(text)) => (found, moves, text),
      (Err(err), ..) | (_, Err(err), _) | (.., Err(err)) => {
         log::warn!("unknown mentions: {err}, they stay @unknown-user");
         return;
      },
   };
   // SAFETY: runs from `prepare` before Discord's threads; the detour takes
   // the placeholder's slot and kind and returns the slot, as it does.
   let placeholder = unsafe {
      crate::hook::<PlaceholderFn>(
         image,
         found.placeholder,
         placeholder_detour as *const () as usize,
         "unknown mention placeholder hook failed",
      )
   };
   // SAFETY: as above; the detour takes the push's five arguments.
   let push = unsafe {
      crate::hook::<PushFn>(
         image,
         found.push,
         push_detour as *const () as usize,
         "mention link hook failed",
      )
   };
   // SAFETY: as above; the detour takes the layout's five arguments.
   let lay_out = unsafe {
      crate::hook::<LayOutFn>(
         image,
         text.lay_out,
         lay_out_detour as *const () as usize,
         "text layout hook failed",
      )
   };
   let hooked = [
      placeholder.is_some_and(|original| PLACEHOLDER.set(original).is_ok()),
      push.is_some_and(|original| PUSH.set(original).is_ok()),
      lay_out.is_some_and(|original| LAY_OUT.set(original).is_ok()),
   ];
   if hooked != [true; 3] {
      return;
   }
   let _ = HOOKED.set(Hooked {
      kind: found.kind,
      user: found.user,
      text: text.size,
      moves,
   });
   log::info!(
      "unknown mentions: hooked the placeholder @ {:#x} and the link push @ {:#x}",
      found.placeholder,
      found.push
   );
}

unsafe extern "C" fn placeholder_detour(out: *mut c_void, kind: u8) -> *mut c_void {
   UNLOADED.set(hovering() && HOOKED.get().is_some_and(|hooked| kind == hooked.kind));
   // SAFETY: forwards the placeholder's own arguments.
   unsafe { (PLACEHOLDER.wait())(out, kind) }
}

unsafe extern "C" fn push_detour(
   builder: *mut c_void,
   text: *const u8,
   len: usize,
   style: *const c_void,
   link: *const u8,
) -> *mut c_void {
   let push = PUSH.wait();
   let hooked = HOOKED.get().filter(|_| UNLOADED.take() && !link.is_null());
   let Some(hooked) = hooked else {
      // SAFETY: forwards the push's own arguments.
      return unsafe { push(builder, text, len, style, link) };
   };
   // SAFETY: the renderer pushes the placeholder it just made with a live link
   // to the user, whose id the locator saw stored there.
   let user = unsafe { link.add(hooked.user).cast::<u64>().read_unaligned() };
   written().insert(user);
   let raw = format!("<@{user}>");
   // SAFETY: as above, and the push copies the text before it returns.
   unsafe { push(builder, raw.as_ptr(), raw.len(), style, link) }
}

/// A mention as its text has it.
enum Named {
   /// `<@id>`.
   Raw(u64),
   /// `@id`, as channel topics write someone Discord has not loaded.
   Topic(u64),
}

impl Named {
   fn read(text: &[u8]) -> Option<Self> {
      let id = |text: &[u8]| str::from_utf8(text).ok()?.parse().ok();
      match text {
         [b'<', b'@', raw @ .., b'>'] => id(raw).map(Self::Raw),
         [b'@', topic @ ..] => id(topic).map(Self::Topic),
         _ => None,
      }
   }
}

/// The innermost `Div` being laid out, until dropped.
pub struct Inside(*mut u8);

impl Inside {
   pub fn enter(div: *mut u8) -> Self {
      Self(INSIDE.replace(div))
   }
}

impl Drop for Inside {
   fn drop(&mut self) {
      INSIDE.set(self.0);
   }
}

unsafe extern "C" fn lay_out_detour(
   text: usize,
   id: usize,
   inspector: usize,
   window: usize,
   app: usize,
) -> usize {
   let div = INSIDE.get();
   if let Some(hooked) = HOOKED.get()
      && !div.is_null()
      && hovering()
   {
      // SAFETY: the live text Discord is laying out, inside the live `Div`.
      unsafe { listen(hooked, div, text) };
   }
   // SAFETY: forwards the layout's own arguments.
   unsafe { (LAY_OUT.wait())(text, id, inspector, window, app) }
}

/// The user the `StyledText` at `text` mentions, when that is all it says and
/// Discord has not loaded them.
///
/// # Safety
///
/// `text` is a live `StyledText` of `size` bytes.
unsafe fn mentioned(text: usize, size: usize) -> Option<u64> {
   // SAFETY: the caller's live `StyledText`.
   let words = unsafe {
      std::slice::from_raw_parts(std::ptr::with_exposed_provenance::<[u8; 8]>(text), size / 8)
   };
   // Every id is short enough for `SharedString` to hold its mention inline,
   // so no word is followed.
   let named = words.windows(3).find_map(|string| {
      let [len, text @ ..] = string.as_flattened() else {
         return None;
      };
      Named::read(text.get(..usize::from(*len))?)
   })?;
   match named {
      Named::Raw(user) => written().contains(&user).then_some(user),
      // A message that says `@1` has no element of its own for it.
      Named::Topic(user) => Some(user),
   }
}

/// Hears the pointer over `div` if it holds the mention `text` of a user
/// Discord has not loaded, and nothing else. Both are built again each frame,
/// so it is asked once per build.
///
/// # Safety
///
/// `div` is the live `Div` being laid out, and `text` a live `StyledText`
/// inside it.
unsafe fn listen(hooked: &Hooked, div: *mut u8, text: usize) {
   // SAFETY: the caller's live `StyledText`.
   let Some(user) = (unsafe { mentioned(text, hooked.text) }) else {
      return;
   };
   // SAFETY: the caller's live `Div`.
   if !matches!(unsafe { crate::views::children(div) }, Some([_])) {
      return;
   }
   // SAFETY: as above.
   let Some(interactivity) = (unsafe { crate::modal::interactivity_at(div) }) else {
      return;
   };
   // SAFETY: `listeners` is the offset of a `Vec` in the `Div`'s live
   // `Interactivity`.
   let listeners = unsafe { interactivity.add(hooked.moves.listeners) };
   if !gpui::holds_listeners(listeners) {
      return;
   }
   // SAFETY: the live `Vec` just checked, Discord's own push for it, and a
   // zero-sized vtable, so GPUI neither reads nor frees the user's id.
   unsafe {
      gpui::push_listener(
         hooked.moves.push,
         listeners.cast(),
         std::ptr::without_provenance_mut(usize::try_from(user).unwrap_or_default()),
         &raw const MOVED,
      );
   }
}

static MOVED: RcFnVtbl = RcFnVtbl::zst(moved as *const c_void);

/// A mouse move as the mention of user `data` hears it. Every mention hears it
/// in the capture phase first, which finds the one under the pointer, then in
/// the bubble phase, where the first tells who that is when it changed.
unsafe fn moved(
   data: *const u8,
   _event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *const c_void,
   _app: *mut u8,
) {
   let _ = std::panic::catch_unwind(|| {
      let before = PHASE.replace(phase);
      if AGAIN.swap(false, Ordering::AcqRel) {
         TOLD.set(0);
      }
      if phase == crate::modal::PHASE_CAPTURE {
         if before != phase {
            UNDER.set(0);
         }
         if crate::modal::hovered(hitbox, window) {
            UNDER.set(data.addr() as u64);
         }
         return;
      }
      let user = UNDER.get();
      if TOLD.replace(user) != user && user != 0 {
         phoenix_runtime::wasm_mention_hover(user);
      }
   });
}
