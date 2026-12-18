//! The author's name in message headers and reply previews, written by
//! plugins (`author-text` and `reply-author-text`).
//!
//! The parts go into Discord's own name node, the one that opens the profile,
//! so they click, underline and open the user's menu as one name. The text
//! Discord made goes in too, hidden, since nothing here could free it.

use std::{
   ffi::c_void,
   sync::OnceLock,
};

use phoenix_hook::image::Image;

use crate::{
   accessories::{
      self,
      NamePart,
   },
   gpui::NodeStyleFn,
   headers::SmolStr,
};

type NodeNewFn = unsafe extern "C" fn() -> *mut c_void;
type ChildNodeFn = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
type TextColorFn = unsafe extern "C" fn(*mut c_void, u32) -> *mut c_void;
type PushTextFn = unsafe extern "C" fn(*mut c_void, *const SmolStr) -> *mut c_void;
type CloneFn = unsafe extern "C" fn(*mut SmolStr, *const SmolStr) -> *mut SmolStr;

struct Fns {
   new:        NodeNewFn,
   child_node: ChildNodeFn,
   color:      TextColorFn,
   push:       PushTextFn,
   style:      NodeStyleFn,
}

static FNS: OnceLock<Fns> = OnceLock::new();
static CLONE: OnceLock<CloneFn> = OnceLock::new();
static HEADER: OnceLock<()> = OnceLock::new();
static REPLY: OnceLock<()> = OnceLock::new();

/// Whether plugins can write names in message headers on this build.
pub fn in_headers() -> bool {
   HEADER.get().is_some()
}

/// Whether plugins can write names in reply previews on this build.
pub fn in_replies() -> bool {
   REPLY.get().is_some()
}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let (header, text, style) = match (
      crate::located::HEADER.get(ix),
      crate::located::HEADER_TEXT.get(ix),
      crate::located::NODE_STYLE.get(ix),
   ) {
      (Ok(header), Ok(text), Ok(style)) => (header, text, style),
      (Err(err), ..) | (_, Err(err), _) | (.., Err(err)) => {
         log::warn!("desktop names: {err}, names keep Discord's text");
         return;
      },
   };
   // SAFETY: decoded from Discord's own calls: nothing; two handles; a handle
   // and a packed color; a handle and the text's address; the handle's
   // address.
   let fns = unsafe {
      Fns {
         new:        std::mem::transmute::<usize, NodeNewFn>(text.new),
         child_node: std::mem::transmute::<usize, ChildNodeFn>(header.child_node),
         color:      std::mem::transmute::<usize, TextColorFn>(text.color),
         push:       std::mem::transmute::<usize, PushTextFn>(text.push),
         style:      std::mem::transmute::<usize, NodeStyleFn>(style),
      }
   };
   if FNS.set(fns).is_err() {
      return;
   }
   for (what, found, detour, hooked) in [
      (
         "header",
         crate::located::AUTHOR_TEXT.get(ix),
         header_detour as *const () as usize,
         &HEADER,
      ),
      (
         "reply",
         crate::located::REPLY_AUTHOR_TEXT.get(ix),
         reply_detour as *const () as usize,
         &REPLY,
      ),
   ] {
      let found = match found {
         Ok(found) => found,
         Err(err) => {
            log::warn!("desktop names: {what}: {err}, names there keep Discord's text");
            continue;
         },
      };
      if let Some(copy) = found.copy {
         // SAFETY: runs from `prepare` before Discord's threads; the site calls
         // the text's clone, whose arguments the detour takes and forwards.
         let clone = unsafe {
            crate::hook_call::<CloneFn>(
               image,
               copy,
               copy_detour as *const () as usize,
               "desktop names: hook failed",
            )
         };
         let Some(clone) = clone else {
            continue;
         };
         let _ = CLONE.set(clone);
      }
      // SAFETY: as above; each site calls `child_node`, whose arguments the
      // detours take and forward.
      let all = found.adds.iter().all(|&site| unsafe {
         crate::hook_call::<ChildNodeFn>(image, site, detour, "desktop names: hook failed")
            .is_some()
      });
      if all {
         let _ = hooked.set(());
         log::info!("desktop names: hooked the {what} name @ {:#x?}", found.adds);
      }
   }
}

unsafe extern "C" fn header_detour(name: *mut c_void, text: *mut c_void) -> *mut c_void {
   // SAFETY: forwards `child_node`'s own arguments.
   unsafe { add(name, text, accessories::author_text) }
}

unsafe extern "C" fn reply_detour(name: *mut c_void, text: *mut c_void) -> *mut c_void {
   // SAFETY: forwards `child_node`'s own arguments.
   unsafe { add(name, text, accessories::reply_author_text) }
}

/// A part's text and its color, without one the name's own.
type Part = (SmolStr, Option<u32>);

/// `text` for a node, or `None` once no more long texts can be kept.
fn node_text(text: &str) -> Option<SmolStr> {
   let kept = crate::edits::kept(text);
   (kept == text).then(|| SmolStr::borrowed(kept))
}

/// What plugins wrote as the name on the message rendering on this thread:
/// each part with its color, and the whole text. `None` leaves Discord's.
fn written(parts: fn(u64) -> Vec<NamePart>) -> Option<(Vec<Part>, SmolStr)> {
   std::panic::catch_unwind(|| {
      let parts = parts(accessories::current_rendering_message_id());
      if parts.is_empty() {
         return None;
      }
      let whole = parts
         .iter()
         .map(|part| part.text.as_str())
         .collect::<String>();
      let texts = parts
         .iter()
         .map(|part| Some((node_text(&part.text)?, part.color)))
         .collect::<Option<_>>()?;
      Some((texts, node_text(&whole)?))
   })
   .ok()
   .flatten()
}

/// The name the node's box is measured by and selecting it copies, which has
/// to be the one drawn.
unsafe extern "C" fn copy_detour(out: *mut SmolStr, name: *const SmolStr) -> *mut SmolStr {
   match (written(accessories::author_text), CLONE.get()) {
      (Some((_, text)), _) => {
         // SAFETY: `out` is the caller's slot for the clone, and `text` owns
         // nothing to drop.
         unsafe { out.write(text) };
         out
      },
      // SAFETY: forwards the clone's own arguments.
      (_, Some(clone)) => unsafe { clone(out, name) },
      (_, None) => out,
   }
}

/// Adds Discord's `text` to its `name` node, hidden behind the parts plugins
/// wrote for the message rendering on this thread when there are some.
///
/// # Safety
///
/// `name` and `text` are the live handles of a `child_node` call.
unsafe fn add(
   name: *mut c_void,
   text: *mut c_void,
   parts: fn(u64) -> Vec<NamePart>,
) -> *mut c_void {
   /// GPUI's `Display::Flex`.
   const FLEX: u8 = 1;
   let Some(fns) = FNS.get() else {
      return name;
   };
   let Some((parts, _)) = written(parts).filter(|_| crate::gpui::layout().is_some()) else {
      // SAFETY: forwarded from the caller.
      return unsafe { (fns.child_node)(name, text) };
   };
   let style = |node: *mut c_void, f: &dyn Fn(&crate::gpui::Style)| {
      // SAFETY: the located getter on a live handle.
      if let Some(style) = unsafe { crate::gpui::Style::of_node(fns.style, node) } {
         f(&style);
      }
   };
   style(text, &|s| s.set(s.at.display, crate::gpui::DISPLAY_NONE));
   // SAFETY: runs on the render thread inside the name's builder, where
   // Discord makes its own nodes; each call takes a live handle and returns
   // one, and `push` moves a `SmolStr` that owns nothing.
   unsafe {
      let name = (fns.child_node)(name, text);
      let mut row = (fns.new)();
      if name.is_null() || row.is_null() {
         return name;
      }
      style(row, &|s| s.set(s.at.display, FLEX));
      for (text, color) in &parts {
         let mut part = (fns.new)();
         if part.is_null() {
            break;
         }
         if let Some(argb) = color {
            part = (fns.color)(part, accessories::argb_to_rgba(*argb));
         }
         part = (fns.push)(part, &raw const *text);
         row = (fns.child_node)(row, part);
      }
      (fns.child_node)(name, row)
   }
}
