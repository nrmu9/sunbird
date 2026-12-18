//! Draws a [`crate::notes::Prepared`] note: its runs follow each other in
//! wrapping rows, so an icon, translated markup and a link read as one
//! sentence.

use std::{
   ffi::c_void,
   mem,
};

use phoenix_runtime::markup::{
   Block,
   LineKind,
   Style as Marks,
};

use super::{
   ALIGN_CENTER,
   Builder,
   CURSOR_POINTING_HAND,
   FLEX_WRAP,
   Look,
   Painter,
   RawDiv,
   RcFnVtbl,
   TEXT_PX,
   words,
};
use crate::{
   markup::Prepared,
   notes::{
      self,
      LinkTarget,
      Run,
   },
};

/// `1.2rem`, which keeps a note tighter than the message's own 22px lines.
const LINE_PX: f32 = 19.2;
/// The space a note keeps from what is above it, half its text size.
const ABOVE_PX: f32 = 8.0;
const ICON_PX: f32 = 16.0;
/// Between an icon and the text after it, a quarter of the text size.
const ICON_GAP_PX: f32 = 4.0;

/// The lines drawn so far and the one being filled.
struct Lines<'a> {
   painter: Painter<'a>,
   column:  RawDiv,
   row:     Option<RawDiv>,
}

pub(in crate::gpui) fn draw(b: &Builder, note: &notes::Prepared, message: u64) -> RawDiv {
   let palette = crate::markup::palette();
   let look = Look {
      px: TEXT_PX,
      line: LINE_PX,
      marks: if note.italic {
         Marks::ITALIC
      } else {
         Marks::NONE
      },
      ..Look::base(palette.muted)
   };
   let mut column = b.v_stack(0.0);
   b.style_div(&mut column, |s| {
      s.length(s.at.padding[0], (b.size)(ABOVE_PX));
   });
   let mut lines = Lines {
      painter: Painter {
         b,
         palette,
         message,
         base: look,
         scale: 1.0,
      },
      column,
      row: None,
   };
   for (nth, run) in note.runs.iter().enumerate() {
      match run {
         Run::Text(text) => {
            for (at, line) in text.split('\n').enumerate() {
               if at > 0 {
                  lines.end();
               }
               for word in words(line) {
                  let word = lines.painter.text(word, &look, false);
                  lines.add(word);
               }
            }
         },
         Run::Markup(prepared) => lines.markup(prepared, nth + 1),
         Run::Icon(path) => {
            let icon = icon(b, path, look.color);
            lines.add(icon);
         },
         Run::Link { text, target } => {
            let link = link(&lines.painter, text, *target);
            lines.add(link);
         },
      }
   }
   if lines.row.is_some() {
      lines.end();
   }
   lines.column
}

impl Lines<'_> {
   fn row(&mut self) -> RawDiv {
      self.row.take().unwrap_or_else(|| {
         let b = self.painter.b;
         let mut row = b.raw_div();
         b.style_div(&mut row, |s| {
            s.set(s.at.display, 1);
            s.set(s.at.flex_wrap, FLEX_WRAP);
            s.set(s.at.align_items, ALIGN_CENTER);
         });
         row
      })
   }

   fn add(&mut self, piece: Option<RawDiv>) {
      if let Some(piece) = piece {
         let row = self.row();
         self.row = Some(self.painter.b.push_div(row, piece));
      }
   }

   /// Ends the line, an empty one when nothing is on it.
   fn end(&mut self) {
      let line = self
         .row
         .take()
         .or_else(|| self.painter.text(" ", &self.painter.base, false));
      if let Some(line) = line {
         self.push(line);
      }
   }

   fn push(&mut self, line: RawDiv) {
      let column = mem::replace(&mut self.column, RawDiv::zeroed());
      self.column = self.painter.b.push_div(column, line);
   }

   /// Adds `prepared`, whose plain lines continue the one being filled and
   /// whose other blocks stand on their own. Its spoilers open apart from those
   /// of the note's other runs, `nth` being this one's, and of the message.
   fn markup(&mut self, prepared: &Prepared, nth: usize) {
      for (at, block) in prepared.markup.blocks.iter().enumerate() {
         if at > 0 && self.row.is_some() {
            self.end();
         }
         let at = nth << 16 | at;
         let (drawn, quoted) = match block {
            Block::Line(line) if line.kind == LineKind::Text && line.bullet == 0 && !line.quote => {
               if line.spans.is_empty() {
                  self.end();
               }
               for (n, span) in line.spans.iter().enumerate() {
                  let row = self.row();
                  let look = self.painter.base;
                  self.row = Some(
                     self
                        .painter
                        .span(prepared, span, &look, false, (at, n), row),
                  );
               }
               continue;
            },
            Block::Line(line) => (self.painter.line(prepared, line, at, false), line.quote),
            Block::Code { text, quote } => (self.painter.code_block(text), *quote),
         };
         if self.row.is_some() {
            self.end();
         }
         let Some(drawn) = drawn else {
            continue;
         };
         self.push(if quoted {
            self.painter.b.push_div(self.painter.quote_bar(), drawn)
         } else {
            drawn
         });
      }
   }
}

fn icon(b: &Builder, path: &'static str, color: [f32; 4]) -> Option<RawDiv> {
   let mut holder = b.raw_div();
   b.style_div(&mut holder, |s| {
      s.float(s.at.flex_shrink, 0.0);
      s.length(s.at.padding[1], (b.size)(ICON_GAP_PX));
   });
   let mut svg = crate::gpui::svg_any(path, (b.size)(ICON_PX), color)?;
   b.push_any(&mut holder, &mut svg).then_some(holder)
}

fn link(painter: &Painter<'_>, text: &str, target: LinkTarget) -> Option<RawDiv> {
   /// Of a boxed [`LinkTarget`], as a type of no size: Discord would free one
   /// that has any with its own allocator after `drop_in_place`.
   static PRESS: RcFnVtbl = RcFnVtbl {
      drop_in_place: drop_target as *const c_void,
      ..RcFnVtbl::zst(link_press as *const c_void)
   };
   let look = Look {
      color: painter.palette.link,
      ..painter.base
   };
   let mut link = painter.text(text, &look, false)?;
   painter.b.style_div(&mut link, |s| {
      s.set(s.at.mouse_cursor, CURSOR_POINTING_HAND);
   });
   // GPUI knows it apart from other messages' by their rows, and an id naming
   // the message would be kept for good.
   #[cfg(x86_desktop)]
   let id = format!("sunbird-note-{:x}-{:x}", target.decorator, target.id);
   #[cfg(x86_desktop)]
   crate::gpui::hover_style(&mut link, &id, |s| {
      if let Some(line) = s.at.underline {
         s.text_line(line, 1.0);
      }
   });
   let data = Box::into_raw(Box::new(target));
   if !crate::modal::listen_mouse_down(&mut link, data.cast(), &PRESS) {
      // SAFETY: no listener took the box made above.
      drop(unsafe { Box::from_raw(data) });
   }
   Some(link)
}

unsafe extern "C" fn drop_target(target: *mut LinkTarget) {
   // SAFETY: GPUI drops its listener once, whose box `link` made.
   drop(unsafe { Box::from_raw(target) });
}

/// Rust ABI like the `Fn::call` slot it fills, see `gpui::element_press`.
unsafe fn link_press(
   data: *const u8,
   event: *mut u8,
   phase: u8,
   hitbox: *const c_void,
   window: *const c_void,
   _app: *mut u8,
) {
   let _ = std::panic::catch_unwind(|| {
      if phase == crate::modal::PHASE_BUBBLE
         && crate::modal::hovered(hitbox, window)
         && crate::double_click::primary_press(event.cast())
      {
         // SAFETY: the listener owns the box `link` made while it is called.
         let target = unsafe { data.cast::<LinkTarget>().read_unaligned() };
         phoenix_runtime::wasm_note_press(target.decorator, target.message, target.id);
      }
   });
}
